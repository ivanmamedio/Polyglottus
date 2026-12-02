//! Integration tests for the full translation pipeline using FakeProvider.
//!
//! These tests validate: import → translate (FakeProvider) → unit storage
//! without needing a real model, GPU, or network.

use pgl_testkit::{
    helpers::{test_repo},
    fixtures::make_translate_request,
    FakeProvider, FakeMode, default_fake_provider,
};
use pgl_app::{ImportBook, ProjectRepository, TranslationMemory, TranslationMemoryEntry};
use pgl_fmt_text::{TxtReader, TxtWriter};
use pgl_domain::{Language, ExportOptions, OutputFormat, LangPair, Unit, UnitKind, MarkedText, SourceRef, SectionId, UnitState, StyleGuide, TranslationMemoryEntry as DomainTMEntry};
use pgl_app::{TranslationLookup, TranslationProvider};
use pgl_domain::style_guide::{FormalityLevel, TypographyRules};
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

/// Helper to create a test unit with deterministic content
fn make_test_unit(text: &str, idx: usize) -> Unit {
    Unit::new(
        SourceRef {
            internal_path: "test.txt".to_string(),
            selector: format!("paragraph[{}]", idx),
            offset: None,
            length: Some(text.len()),
        },
        UnitKind::Paragraph,
        MarkedText::new(text),
        SectionId::new(),
        Uuid::nil(),
    )
}

#[tokio::test]
async fn test_full_pipeline_txt() {
    let (_temp, repo) = test_repo().await;

    let import = ImportBook::new(vec![Arc::new(TxtReader::new())], repo.clone());

    // Create a test TXT file
    let txt_path = std::env::temp_dir().join(format!("polyglottus_test_{}.txt", Uuid::new_v4()));
    std::fs::write(&txt_path, "Hello world.\n\nSecond paragraph.").unwrap();

    let project = import.execute(&txt_path, Some("Test TXT".to_string())).await
        .expect("Import should succeed");

    // Get job_id and units from the job in memory
    let job_id = project.jobs.values().next().unwrap().id;
    let job = project.jobs.values().next().unwrap().clone();
    assert!(!job.units.is_empty(), "Job should have units");

    // Save job to DB
    ProjectRepository::save_job(repo.as_ref(), &job, &project.id).await.expect("Save job");

    // Translate and save the first unit
    let provider = FakeProvider::new(FakeMode::Prefix);
    let first_unit = job.units.values().next().unwrap().clone();
    let req = make_translate_request(vec![first_unit.clone()]);
    let resp = TranslationProvider::translate(&provider, req).await.expect("Translation should succeed");
    if let Some(trans) = resp.translations.first() {
        let mut unit_mut = first_unit.clone();
        unit_mut.apply_translation(trans.translated_text.clone()).expect("Apply translation");
        ProjectRepository::save_unit(repo.as_ref(), &unit_mut, &job_id).await.expect("Save unit");
    }

    // Verify the unit was saved to DB by loading it back
    let saved_unit = ProjectRepository::load_unit(repo.as_ref(), &first_unit.id).await
        .expect("Load unit")
        .expect("Unit should exist in DB");
    assert!(saved_unit.translation.is_some(), "Unit should have translation");

    // Cleanup
    let _ = std::fs::remove_file(&txt_path);
}

#[tokio::test]
async fn test_fake_provider_modes() {
    let provider = FakeProvider::new(FakeMode::ReverseWords);
    let req = make_translate_request(vec![
        make_test_unit("Hello world", 0),
        make_test_unit("Foo bar baz", 1),
    ]);

    let resp = TranslationProvider::translate(&provider, req).await.expect("Translation should succeed");
    assert_eq!(resp.translations.len(), 2);
    assert_eq!(resp.translations[0].translated_text.raw, "world Hello");
    assert_eq!(resp.translations[1].translated_text.raw, "baz bar Foo");
}

#[tokio::test]
async fn test_fake_provider_placeholder_error() {
    let provider = FakeProvider::new(FakeMode::PlaceholderError);
    let req = make_translate_request(vec![make_test_unit("Hello <b>world</b>", 0)]);

    let resp = TranslationProvider::translate(&provider, req).await.expect("Translation should succeed");
    // PlaceholderError mode returns text without placeholders - QA should flag this
    assert!(resp.translations[0].translated_text.raw.contains("TRANSLATION WITHOUT PLACEHOLDERS"));
}

#[tokio::test]
async fn test_lang_pair_and_style_guide() {
    let guide = StyleGuide::default_for(Language::new("pt-BR"));
    assert_eq!(guide.formality, FormalityLevel::Neutral);
    assert_eq!(guide.pronouns.formal_pronoun, "você");

    let prompt = guide.to_system_prompt();
    assert!(prompt.contains("pt-br"));
    assert!(prompt.contains("neutral"));
}

#[tokio::test]
async fn test_tm_store_and_lookup() {
    let (_temp, repo) = test_repo().await;

    let source_lang = Language::new("en");
    let target_lang = Language::new("pt-BR");

    // Inicialmente, não deve haver entrada na TM
    let result = repo.lookup("Hello world", &source_lang, &target_lang, None).await
        .expect("TM lookup should not fail");
    assert!(result.is_none(), "TM should be empty initially");

    // Armazena uma entrada
    let entry = TranslationMemoryEntry::new(
        "Hello world".to_string(),
        "Olá mundo".to_string(),
        source_lang.clone(),
        target_lang.clone(),
        None,
        1.0,
    );
    repo.store(&entry).await.expect("TM store should not fail");

    // Deve encontrar a entrada armazenada
    let found = repo.lookup("Hello world", &source_lang, &target_lang, None).await
        .expect("TM lookup should not fail");
    assert!(found.is_some(), "TM should find the stored entry");
    let found = found.unwrap();
    assert_eq!(found.source_text, "Hello world");
    assert_eq!(found.target_text, "Olá mundo");
    assert_eq!(found.quality_score, 1.0);
    assert_eq!(found.usage_count, 0);
}

#[tokio::test]
async fn test_tm_lookup_miss() {
    let (_temp, repo) = test_repo().await;

    let source_lang = Language::new("en");
    let target_lang = Language::new("pt-BR");

    // Texto não encontrado deve retornar None
    let result = repo.lookup("Texto inexistente", &source_lang, &target_lang, None).await
        .expect("TM lookup should not fail");
    assert!(result.is_none(), "TM should not find non-existent text");
}

#[tokio::test]
async fn test_tm_search_partial() {
    let (_temp, repo) = test_repo().await;

    let source_lang = Language::new("en");
    let target_lang = Language::new("pt-BR");

    // Armazena várias entradas
    for i in 0..5 {
        let entry = TranslationMemoryEntry::new(
            format!("Test sentence {}", i),
            format!("Frase de teste {}", i),
            source_lang.clone(),
            target_lang.clone(),
            None,
            0.9,
        );
        repo.store(&entry).await.expect("TM store should not fail");
    }

    // Busca parcial deve retornar resultados
    let results = repo.search("Test sentence", &source_lang, &target_lang, 10).await
        .expect("TM search should not fail");
    assert!(!results.is_empty(), "TM search should find partial matches");
    assert!(results.len() <= 5, "Should not return more than stored entries");

    // Busca com termo inexistente deve retornar vazio
    let results = repo.search("xyzzy nothing", &source_lang, &target_lang, 10).await
        .expect("TM search should not fail");
    assert!(results.is_empty(), "TM search should return empty for non-existent text");
}

#[tokio::test]
async fn test_tm_export_import_tmx() {
    let (_temp, repo) = test_repo().await;

    let source_lang = Language::new("en");
    let target_lang = Language::new("pt-BR");

    // Armazena uma entrada
    let entry = TranslationMemoryEntry::new(
        "Good morning".to_string(),
        "Bom dia".to_string(),
        source_lang.clone(),
        target_lang.clone(),
        None,
        1.0,
    );
    repo.store(&entry).await.expect("TM store should not fail");

    // Exporta para TMX
    let tmx = repo.export_tmx(&source_lang, &target_lang).await
        .expect("TM export should not fail");
    assert!(tmx.contains("Good morning"), "TMX should contain source text");
    assert!(tmx.contains("Bom dia"), "TMX should contain target text");
    assert!(tmx.contains("<tmx"), "Should be valid TMX");

    // Cria um novo repo e importa o TMX
    let (_temp2, repo2) = test_repo().await;
    let imported = repo2.import_tmx(&tmx, &source_lang, &target_lang).await
        .expect("TM import should not fail");
    assert_eq!(imported, 1, "Should import 1 entry");

    // Verifica que a entrada importada pode ser encontrada
    let found = repo2.lookup("Good morning", &source_lang, &target_lang, None).await
        .expect("TM lookup should not fail");
    assert!(found.is_some(), "Imported entry should be findable");
    assert_eq!(found.unwrap().target_text, "Bom dia");
}

#[tokio::test]
async fn test_tm_context_match() {
    let (_temp, repo) = test_repo().await;

    let source_lang = Language::new("en");
    let target_lang = Language::new("pt-BR");

    // Armazena com contexto
    let entry = TranslationMemoryEntry::new(
        "Chapter 1".to_string(),
        "Capítulo 1".to_string(),
        source_lang.clone(),
        target_lang.clone(),
        Some("heading".to_string()),
        1.0,
    );
    repo.store(&entry).await.expect("TM store should not fail");

    // Sem contexto não deve encontrar (contexto diferente)
    let result = repo.lookup("Chapter 1", &source_lang, &target_lang, None).await
        .expect("TM lookup should not fail");
    assert!(result.is_none(), "Should not match without context when stored with context");

    // Com o contexto correto deve encontrar
    let result = repo.lookup("Chapter 1", &source_lang, &target_lang, Some("heading")).await
        .expect("TM lookup should not fail");
    assert!(result.is_some(), "Should match with correct context");
    assert_eq!(result.unwrap().target_text, "Capítulo 1");
}
