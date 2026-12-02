//! Memória de tradução (Translation Memory - TM)
//! Armazena pares source/target já traduzidos para reaproveitamento.

use super::Language;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// Entrada da memória de tradução (TM)
///
/// Armazena um par source/target já traduzido, com score de qualidade
/// e contexto opcional para reaproveitamento em trabalhos futuros.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranslationMemoryEntry {
    /// Texto de origem
    pub source_text: String,
    /// Tradução correspondente no idioma de destino
    pub target_text: String,
    /// Idioma de origem (código BCP 47)
    pub source_lang: Language,
    /// Idioma de destino (código BCP 47)
    pub target_lang: Language,
    /// Contexto opcional (texto ao redor, seção, capítulo, etc.)
    pub context: Option<String>,
    /// Score de qualidade (0.0 a 1.0), 1.0 = tradução revisada/aprovada
    pub quality_score: f32,
    /// Número de vezes que esta entrada foi reutilizada
    pub usage_count: u32,
    /// Data de criação da entrada
    #[serde(default = "SystemTime::now")]
    pub created_at: SystemTime,
    /// Data de última atualização
    #[serde(default = "SystemTime::now")]
    pub updated_at: SystemTime,
}

impl TranslationMemoryEntry {
    /// Cria uma nova entrada de TM
    pub fn new(
        source_text: String,
        target_text: String,
        source_lang: Language,
        target_lang: Language,
        context: Option<String>,
        quality_score: f32,
    ) -> Self {
        let now = SystemTime::now();
        Self {
            source_text,
            target_text,
            source_lang,
            target_lang,
            context,
            quality_score,
            usage_count: 0,
            created_at: now,
            updated_at: now,
        }
    }

    /// Incrementa o contador de uso
    pub fn increment_usage(&mut self) {
        self.usage_count += 1;
        self.updated_at = SystemTime::now();
    }

    /// Verifica se a entrada é uma correspondência exata (mesmo texto source e contexto)
    pub fn is_exact_match(&self, source: &str, context: Option<&str>) -> bool {
        self.source_text == source && self.context.as_deref() == context
    }

    /// Verifica se o score de qualidade está acima de um limiar
    pub fn meets_quality_threshold(&self, threshold: f32) -> bool {
        self.quality_score >= threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::Language;

    #[test]
    fn tm_entry_creation() {
        let entry = TranslationMemoryEntry::new(
            "Hello world".into(),
            "Olá mundo".into(),
            Language::new("en"),
            Language::new("pt-BR"),
            Some("greeting".into()),
            1.0,
        );
        assert_eq!(entry.source_text, "Hello world");
        assert_eq!(entry.target_text, "Olá mundo");
        assert_eq!(entry.quality_score, 1.0);
        assert_eq!(entry.usage_count, 0);
    }

    #[test]
    fn tm_entry_increment_usage() {
        let mut entry = TranslationMemoryEntry::new(
            "Test".into(),
            "Teste".into(),
            Language::new("en"),
            Language::new("pt"),
            None,
            0.9,
        );
        entry.increment_usage();
        assert_eq!(entry.usage_count, 1);
        entry.increment_usage();
        assert_eq!(entry.usage_count, 2);
    }

    #[test]
    fn tm_entry_exact_match() {
        let entry = TranslationMemoryEntry::new(
            "Hello".into(),
            "Olá".into(),
            Language::new("en"),
            Language::new("pt"),
            Some("ctx".into()),
            1.0,
        );
        assert!(entry.is_exact_match("Hello", Some("ctx")));
        assert!(!entry.is_exact_match("Hello", None));
        assert!(!entry.is_exact_match("Hi", Some("ctx")));
    }

    #[test]
    fn tm_entry_quality_threshold() {
        let entry = TranslationMemoryEntry::new(
            "Test".into(),
            "Teste".into(),
            Language::new("en"),
            Language::new("pt"),
            None,
            0.8,
        );
        assert!(entry.meets_quality_threshold(0.7));
        assert!(!entry.meets_quality_threshold(0.9));
    }
}
