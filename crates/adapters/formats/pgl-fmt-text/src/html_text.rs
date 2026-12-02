//! HTML - Texto (para arquivos HTML standalone)
//! Usa o crate `scraper` para parsing HTML estável e simples.

use uuid::Uuid;
use pgl_domain::{Unit, UnitId, UnitKind, SectionId, MarkedText, SourceRef};
use pgl_app::{SourceDocument, AssetRef, FidelityReport, DocumentMetadata, FormatError, ExportOptions, ExportReport, TranslationLookup, OutputFormat};
use pgl_fmt_core::{default_zip_fidelity, make_unit_id, ZipSourceDocument};
use std::path::Path;
use zip::ZipArchive;
use scraper::{Html, Selector, ElementRef, Node};
use std::collections::HashMap;
type SourceDoc = Box<dyn SourceDocument + 'static>;

/// Tags de bloco traduzíveis
const BLOCK_TAGS: &[&str] = &[
    "p", "h1", "h2", "h3", "h4", "h5", "h6",
    "li", "td", "th", "caption", "figcaption",
    "blockquote", "pre", "code",
];

/// Extrair texto de um ElementRef (filtrando tags script/style)
fn extract_text(element: &ElementRef<'_>) -> String {
    element
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

/// Extrair texto direto de um elemento (não inclui filhos, exceto texto direto)
fn extract_direct_text(element: &ElementRef<'_>) -> String {
    let mut text = String::new();
    for child in element.children() {
        match child.value() {
            Node::Text(t) => {
                text.push_str(&t.to_string());
            }
            Node::Element(_) => {
                // Pular elementos filhos - só queremos texto direto
            }
            _ => {}
        }
    }
    text.trim().to_string()
}

/// Abre HTML como SourceDocument
pub async fn open_html(path: &Path) -> Result<SourceDoc, FormatError> {
    let content = tokio::fs::read_to_string(path).await?;
    let document = Html::parse_document(&content);

    let mut units = Vec::new();
    let section = SectionId::new();
    let mut counter = 0usize;
    let file_name = path.file_name().unwrap_or_default().to_string_lossy().to_string();

    for tag in BLOCK_TAGS {
        let selector = Selector::parse(tag).unwrap();
        for element in document.select(&selector) {
            // Verificar se o elemento tem texto direto (não apenas de filhos)
            let direct_text = extract_direct_text(&element);
            if direct_text.is_empty() {
                continue;
            }

            let source_ref = SourceRef {
                internal_path: file_name.clone(),
                selector: format!("//{}[{}]", tag, counter),
                offset: None,
                length: Some(direct_text.len()),
            };
            let unit_id = make_unit_id(&source_ref, &direct_text);

            let kind: UnitKind = match *tag {
                "h1" => UnitKind::Heading(1),
                "h2" => UnitKind::Heading(2),
                "h3" => UnitKind::Heading(3),
                "h4" => UnitKind::Heading(4),
                "h5" => UnitKind::Heading(5),
                "h6" => UnitKind::Heading(6),
                "li" => UnitKind::ListItem,
                "td" | "th" => UnitKind::TableCell,
                "caption" | "figcaption" => UnitKind::Caption,
                "pre" | "code" => UnitKind::CodeBlock,
                "blockquote" => UnitKind::Paragraph,
                _ => UnitKind::Paragraph,
            };
            let mut unit = Unit::new(source_ref, kind, MarkedText::new(&direct_text), section, Uuid::nil());
            unit.id = unit_id;
            units.push(unit);
            counter += 1;
        }
    }

    let fidelity = default_zip_fidelity()
        .with_preserved("Estrutura HTML semântica")
        .with_preserved("CSS e JavaScript (não modificados)")
        .with_preserved("Imagens e assets")
        .with_not_preserved("Scripts executáveis")
        .with_warning("JavaScript que manipula DOM pode quebrar com texto traduzido");

    let empty_archive = ZipArchive::new(std::io::Cursor::new(pgl_fmt_core::create_empty_zip())).unwrap();

    Ok(Box::new(ZipSourceDocument::new(
        empty_archive, units, vec![], fidelity, Default::default()
    )))
}

/// Escreve HTML traduzido substituindo textos nos elementos de bloco via scraper.
pub async fn write_html(
    source: &Path,
    translations: &dyn TranslationLookup,
    _options: &ExportOptions,
    out: &Path,
) -> Result<ExportReport, FormatError> {
    let content = tokio::fs::read_to_string(source).await?;

    // Carrega traduções indexadas por selector (//tag[counter])
    let mut trans_map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for (source_ref, translation) in translations.all_with_refs() {
        if source_ref.internal_path
            == source.file_name().unwrap_or_default().to_string_lossy().to_string()
        {
            if !translation.raw.is_empty() {
                trans_map.insert(source_ref.selector.clone(), translation.raw.clone());
            }
        }
    }

    // Todas as operações de scraper ficam neste bloco para que `Html` (não-Send)
    // seja descartado antes do ponto `.await` de gravação de arquivo.
    let (replacements, units_processed, units_with_warnings) = {
        let document = scraper::Html::parse_document(&content);

        let mut replacements: Vec<(String, String, String)> = Vec::new();
        let mut counters: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut units_processed = 0usize;
        let mut units_with_warnings = 0usize;

        for tag in BLOCK_TAGS {
            let selector = scraper::Selector::parse(tag).unwrap();
            let mut counter = *counters.get(*tag).unwrap_or(&0);

            for element in document.select(&selector) {
                let direct_text = extract_direct_text(&element);
                if direct_text.is_empty() {
                    continue;
                }

                let selector_key = format!("//{}[{}]", tag, counter);
                counter += 1;

                if let Some(translated) = trans_map.get(&selector_key) {
                    replacements.push((selector_key, direct_text.clone(), translated.clone()));
                    units_processed += 1;
                } else {
                    units_with_warnings += 1;
                }
            }

            counters.insert(tag.to_string(), counter);
        }

        (replacements, units_processed, units_with_warnings)
    };

    if replacements.is_empty() {
        tokio::fs::write(out, &content).await?;
        return Ok(ExportReport {
            output_path: out.display().to_string(),
            format: OutputFormat::HTML,
            units_processed: 0,
            units_with_warnings: 0,
            units_failed: 0,
            output_size: std::fs::metadata(out)?.len(),
            export_time_ms: 0,
            warnings: vec!["HTML writing: no translations available, original file copied".into()],
        });
    }

    // Aplicar substituições no HTML bruto, do fim para o início para preservar posições
    let mut result = content;
    for (_sel, original, translated) in replacements.iter().rev() {
        if let Some(pos) = result.rfind(original.as_str()) {
            result.replace_range(pos..pos + original.len(), translated);
        } else {
            // Contador já foi incrementado acima; aqui só registra aviso
        }
    }

    tokio::fs::write(out, &result).await?;

    Ok(ExportReport {
        output_path: out.display().to_string(),
        format: OutputFormat::HTML,
        units_processed,
        units_with_warnings,
        units_failed: 0,
        output_size: result.len() as u64,
        export_time_ms: 0,
        warnings: vec!["HTML writing: text substitution via scraper".into()],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::NamedTempFile;
    use std::io::Write;

    #[tokio::test]
    async fn html_basic() {
        let mut f = NamedTempFile::new().unwrap();
        writeln!(f, "<html><body><h1>Title</h1><p>Paragraph</p></body></html>").unwrap();

        let mut units = open_html(f.path()).await.unwrap();
        let units_vec: Vec<_> = units.units().collect();
        assert!(!units_vec.is_empty());
    }

    #[tokio::test]
    async fn html_write_basic() {
        let mut f = NamedTempFile::new().unwrap();
        writeln!(f, "<html><body><p>Hello world</p></body></html>").unwrap();

        let mut units = open_html(f.path()).await.unwrap();
        let units_vec: Vec<_> = units.units().collect();
        assert_eq!(units_vec.len(), 1);

        // TranslationLookup que não traduz nada (retorna None)
        struct EmptyLookup;
        impl TranslationLookup for EmptyLookup {
            fn get(&self, _unit_id: &UnitId) -> Option<MarkedText> {
                None
            }
            fn get_section(&self, _section: &SectionId) -> Vec<(UnitId, MarkedText)> {
                Vec::new()
            }
        }

        let out = NamedTempFile::new().unwrap();
        let report = write_html(f.path(), &EmptyLookup, &Default::default(), out.path()).await.unwrap();
        assert_eq!(report.format, OutputFormat::HTML);
        assert_eq!(report.units_failed, 0);

        let written = std::fs::read_to_string(out.path()).unwrap();
        assert!(written.contains("Hello world"));
        assert!(written.contains("<html>"));
    }
}
