//! Casos de uso da aplicação + Portas (traits) para adaptadores
//!
//! Este crate define a lógica de negócio (use cases) e as interfaces
//! (traits) que os adaptadores de infraestrutura devem implementar.
//! O domínio puro (pgl-domain) não conhece estas traits.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(clippy::all, clippy::pedantic, clippy::nursery, clippy::cargo)]

pub mod events;

use std::path::Path;
use std::sync::Arc;
use std::collections::HashMap;

use pgl_domain::unit::PlaceholderError;
use uuid::Uuid;
use serde::{Serialize, Deserialize};
use parking_lot::Mutex;
use async_trait::async_trait;

/// Erros da camada de aplicação
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Format not supported: {0}")]
    UnsupportedFormat(String),

    #[error("Format error: {0}")]
    Format(#[from] FormatError),

    #[error("Provider error: {0}")]
    Provider(#[from] ProviderError),

    #[error("Storage error: {0}")]
    Storage(#[from] StorageError),

    #[error("OCR error: {0}")]
    Ocr(#[from] OcrError),

    #[error("Secrets error: {0}")]
    Secrets(#[from] SecretsError),

    #[error("Models error: {0}")]
    Models(#[from] ModelsError),

    #[error("Translation memory error: {0}")]
    TranslationMemory(#[from] TranslationMemoryError),

    #[error("Project not found: {0}")]
    ProjectNotFound(Uuid),

    #[error("Job not found: {0}")]
    JobNotFound(Uuid),

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Internal error: {0}")]
    Internal(#[from] anyhow::Error),
}

impl From<PlaceholderError> for AppError {
    fn from(e: PlaceholderError) -> Self {
        AppError::Validation(e.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Validation(e.to_string())
    }
}

/// Re-export dos tipos de domínio mais usados
pub use pgl_domain::{
    Capabilities, ExportOptions, ExportReport, FidelityReport, Glossary,
    Job, JobConfig, JobProgress, JobState, LangPair, Language, MarkedText, OutputFormat,
    Project, QaResult, QaSeverity, QaWarning, QaWarningCode, SectionId,
    Segment, SegmentationRule, SourceRef, StyleGuide, TokenUsage, TranslateRequest,
    TranslateResponse, TranslationMemoryEntry, Unit, UnitId, UnitKind, UnitState, UnitTranslation,
};

/// Prelude conveniente
pub mod prelude {
    pub use crate::{
        AppError, FormatReader, FormatWriter, FormatError, ProviderError, OcrEngine,
        OcrError, ProjectRepository, StorageError, SecretStore, SecretsError,
        TranslationProvider, ModelCatalog, TranslationMemory, ModelsError, EventSink,
        ImportBook, PlanTranslation, ExecuteJob, ReviewUnit, ExportBook,
    };
    pub use crate::registry::FormatRegistry;
    pub use crate::prompt::{PromptBuilder, PromptStyle};
    // pub use pgl_domain::prelude::*;
}

// ============================================================================
// PORTAS (Traits) - Interface para adaptadores
// ============================================================================

/// Erro de formato
#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("Sniffing failed: {0}")]
    SniffingFailed(String),

    #[error("Parse error: {0}")]
    ParseError(String),

    #[error("Write error: {0}")]
    WriteError(String),

    #[error("Validation error: {0}")]
    ValidationError(String),

    #[error("Fidelity check failed: {0}")]
    FidelityError(String),

    #[error("Zip error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("UTF-8 error: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),

    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
}

/// Leitor de formato: extrai unidades de forma incremental (streaming)
#[async_trait]
pub trait FormatReader: Send + Sync + 'static {
    /// Identificador único do formato (ex: "epub", "docx")
    fn id(&self) -> FormatId;

    /// Tenta detectar se é este formato (magic bytes, extensão)
    fn sniff(&self, name: &str, head: &[u8]) -> Confidence;

    /// Abre documento e retorna iterator de unidades
    async fn open(&self, path: &Path) -> Result<Box<dyn SourceDocument + 'static>, FormatError>;

    /// Extensões de arquivo suportadas
    fn extensions(&self) -> &'static [&'static str];

    /// Tipos MIME suportados
    fn mime_types(&self) -> &'static [&'static str] { &[] }
}

/// Identificador de formato
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FormatId(pub &'static str);

impl FormatId {
    pub const EPUB: FormatId = FormatId("epub");
    pub const HTML: FormatId = FormatId("html");
    pub const TXT: FormatId = FormatId("txt");
    pub const MD: FormatId = FormatId("md");
    pub const SRT: FormatId = FormatId("srt");
    pub const VTT: FormatId = FormatId("vtt");
    pub const DOCX: FormatId = FormatId("docx");
    pub const PPTX: FormatId = FormatId("pptx");
    pub const XLSX: FormatId = FormatId("xlsx");
    pub const ODT: FormatId = FormatId("odt");
    pub const ODP: FormatId = FormatId("odp");
    pub const ODS: FormatId = FormatId("ods");
    pub const FB2: FormatId = FormatId("fb2");
    pub const PDF: FormatId = FormatId("pdf");
    pub const PO: FormatId = FormatId("po");
    pub const XLIFF: FormatId = FormatId("xliff");
    pub const TMX: FormatId = FormatId("tmx");
    pub const JSON_I18N: FormatId = FormatId("json-i18n");

    /// Converte FormatId para OutputFormat
    pub fn to_output_format(&self) -> OutputFormat {
        match self.0 {
            "epub" => OutputFormat::EPUB,
            "docx" => OutputFormat::DOCX,
            "pptx" => OutputFormat::PPTX,
            "xlsx" => OutputFormat::XLSX,
            "odt" => OutputFormat::ODT,
            "odp" => OutputFormat::ODP,
            "ods" => OutputFormat::ODS,
            "html" => OutputFormat::HTML,
            "txt" => OutputFormat::TXT,
            "md" => OutputFormat::MD,
            "pdf" => OutputFormat::PDF,
            "srt" => OutputFormat::SRT,
            "vtt" => OutputFormat::VTT,
            "xliff" => OutputFormat::XLIFF,
            "tmx" => OutputFormat::TMX,
            "po" => OutputFormat::PO,
            "json-i18n" => OutputFormat::JSON_I18N,
            _ => OutputFormat::SameAsSource,
        }
    }
}

/// Confiança na detecção (0-100)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Confidence(pub u8);

impl Confidence {
    pub fn none() -> Self { Self(0) }
    pub fn low() -> Self { Self(25) }
    pub fn medium() -> Self { Self(50) }
    pub fn high() -> Self { Self(75) }
    pub fn certain() -> Self { Self(100) }
    pub fn value(&self) -> u8 { self.0 }
}

/// Documento fonte aberto (produz unidades via streaming)
#[async_trait]
pub trait SourceDocument: Send + Sync + 'static {
    /// Iterator de unidades (streaming - não carrega tudo na memória)
    fn units(&mut self) -> Box<dyn Iterator<Item = Result<Unit, FormatError>> + '_>;

    /// Assets referenciados (imagens, fontes, CSS, etc.)
    fn assets(&self) -> Vec<AssetRef>;

    /// Relatório de fidelidade do formato
    fn fidelity(&self) -> FidelityReport;

    /// Metadados do documento
    fn metadata(&self) -> DocumentMetadata;
}

/// Referência a asset (imagem, fonte, etc.)
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AssetRef {
    pub id: String,
    pub internal_path: String,
    pub mime_type: String,
    pub size: u64,
    pub hash: String, // SHA-256 para deduplicação
}

/// Metadados do documento
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, Default)]
pub struct DocumentMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub language: Option<Language>,
    pub subject: Option<String>,
    pub description: Option<String>,
    pub created: Option<String>,
    pub modified: Option<String>,
    pub page_count: Option<usize>,
    pub word_count: Option<usize>,
}

/// Escritor de formato: aplica traduções ao original (patch no lugar) ou regenera
#[async_trait]
pub trait FormatWriter: Send + Sync + 'static {
    fn id(&self) -> FormatId;

    /// Aplica traduções e gera arquivo de saída
    async fn write(
        &self,
        source: &Path,
        translations: &dyn TranslationLookup,
        options: &ExportOptions,
        out: &Path,
    ) -> Result<ExportReport, FormatError>;

    /// Verifica se suporta saída bilíngue
    fn supports_bilingual(&self) -> bool { false }

    /// Formatos de saída suportados
    fn output_formats(&self) -> &'static [OutputFormat];
}

/// Lookup de traduções para escrita
pub trait TranslationLookup: Send + Sync {
    fn get(&self, unit_id: &UnitId) -> Option<MarkedText>;
    fn get_section(&self, section: &SectionId) -> Vec<(UnitId, MarkedText)>;

    /// Retorna todas as traduções com seus source_refs, para uso em escritores
    /// de formato que precisam mapear tradução → nó original (patch no lugar).
    fn all_with_refs(&self) -> Vec<(SourceRef, MarkedText)> {
        // Default: vazio. Implementações que sabem os source_refs devem sobrescrever.
        Vec::new()
    }
}

/// Provedor de tradução
#[async_trait]
pub trait TranslationProvider: Send + Sync + 'static {
    fn capabilities(&self) -> Capabilities;

    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse, ProviderError>;

    /// Health check
    async fn health_check(&self) -> Result<(), ProviderError> { Ok(()) }

    /// Lista modelos disponíveis
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> { Ok(vec![]) }
}

/// Erro de provedor
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("Authentication failed: {0}")]
    AuthFailed(String),

    #[error("Rate limited: retry after {0:?}")]
    RateLimited(std::time::Duration),

    #[error("Model not found: {0}")]
    ModelNotFound(String),

    #[error("Context too long: {0} tokens (max {1})")]
    ContextTooLong(usize, usize),

    #[error("Invalid request: {0}")]
    InvalidRequest(String),

    #[error("Provider error: {0}")]
    Provider(String),

    #[error("Network error: {0}")]
    Network(#[from] reqwest::Error),

    #[error("Timeout")]
    Timeout,
}

/// Info de modelo
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub languages: Vec<Language>,
    pub max_context: usize,
    pub is_local: bool,
    pub size_gb: Option<f32>,
    pub license: Option<String>,
}

/// Motor OCR
#[async_trait]
pub trait OcrEngine: Send + Sync + 'static {
    fn id(&self) -> &'static str;
    fn supported_languages(&self) -> &'static [Language];

    async fn recognize(&self, image: &[u8], mime: &str, lang_hint: Option<&Language>)
        -> Result<OcrResult, OcrError>;
}

/// Resultado de OCR
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OcrResult {
    pub text: String,
    pub confidence: f32,
    pub language: Option<Language>,
    pub bounding_boxes: Vec<BoundingBox>,
}

/// Bounding box de texto detectado
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BoundingBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub text: String,
    pub confidence: f32,
}

/// Erro de OCR
#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("Unsupported image format: {0}")]
    UnsupportedFormat(String),

    #[error("Recognition failed: {0}")]
    RecognitionFailed(String),

    #[error("Language not supported: {0}")]
    LanguageNotSupported(String),

    #[error("Engine error: {0}")]
    Engine(String),
}

/// Repositório de projetos (persistência)
#[async_trait]
pub trait ProjectRepository: Send + Sync + 'static {
    async fn save_project(&self, project: &Project) -> Result<(), StorageError>;
    async fn load_project(&self, id: &Uuid) -> Result<Option<Project>, StorageError>;
    async fn delete_project(&self, id: &Uuid) -> Result<(), StorageError>;
    async fn list_projects(&self) -> Result<Vec<ProjectSummary>, StorageError>;

    async fn save_job(&self, job: &Job, project_id: &Uuid) -> Result<(), StorageError>;
    async fn load_job(&self, id: &Uuid) -> Result<Option<Job>, StorageError>;
    async fn list_jobs(&self, project_id: &Uuid) -> Result<Vec<JobSummary>, StorageError>;

    /// Encontra o projeto que contém um job
    async fn find_project_for_job(&self, job_id: &Uuid) -> Result<Option<Project>, StorageError>;

    async fn save_unit(&self, unit: &Unit, job_id: &Uuid) -> Result<(), StorageError>;
    async fn load_unit(&self, id: &UnitId) -> Result<Option<Unit>, StorageError>;
    async fn load_units(&self, job_id: &Uuid, states: &[UnitState]) -> Result<Vec<Unit>, StorageError>;
    async fn update_unit_state(&self, id: &UnitId, state: UnitState) -> Result<(), StorageError>;
    async fn update_unit_translation(&self, id: &UnitId, translation: &MarkedText, warnings: &[QaWarning]) -> Result<(), StorageError>;
}

/// Erro de storage
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Constraint violation: {0}")]
    Constraint(String),

    #[error("Serialization error: {0}")]
    Serialization(String),

    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Database error: {0}")]
    Sqlx(#[from] sqlx::Error),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Migration error: {0}")]
    Migration(String),
}

/// Resumo de projeto para listagem
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProjectSummary {
    pub id: Uuid,
    pub name: String,
    pub source_file: String,
    pub source_format: String,
    pub created_at: String,
    pub updated_at: String,
    pub overall_progress: u8,
}

/// Resumo de job para listagem
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JobSummary {
    pub id: Uuid,
    pub project_id: Uuid,
    pub target_language: Language,
    pub state: JobState,
    pub progress: JobProgress,
    pub created_at: String,
    pub updated_at: String,
}

/// Cofre de segredos (chaves de API)
#[async_trait]
pub trait SecretStore: Send + Sync + 'static {
    async fn get(&self, key: &str) -> Result<Option<String>, SecretsError>;
    async fn set(&self, key: &str, value: &str) -> Result<(), SecretsError>;
    async fn delete(&self, key: &str) -> Result<(), SecretsError>;
    async fn list(&self) -> Result<Vec<String>, SecretsError>;
}

/// Erro de segredos
#[derive(Debug, thiserror::Error)]
pub enum SecretsError {
    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Access denied: {0}")]
    AccessDenied(String),

    #[error("Backend error: {0}")]
    Backend(String),
}

/// Catálogo de modelos
#[async_trait]
pub trait ModelCatalog: Send + Sync + 'static {
    async fn detect_hardware(&self) -> Result<HardwareProfile, ModelsError>;
    async fn recommend_model(&self, profile: &HardwareProfile, lang_pair: &LangPair) -> Result<ModelRecommendation, ModelsError>;
    async fn download_model(&self, model_id: &str, progress: Arc<dyn Fn(u64, u64) + Send + Sync>) -> Result<ModelInfo, ModelsError>;
    async fn list_installed(&self) -> Result<Vec<ModelInfo>, ModelsError>;
    async fn remove_model(&self, model_id: &str) -> Result<(), ModelsError>;
    async fn get_model_path(&self, model_id: &str) -> Result<Option<std::path::PathBuf>, ModelsError>;
}

/// Porta de Memória de Tradução (Translation Memory - TM)
///
/// Armazena e consulta pares source/target já traduzidos para reaproveitamento
/// em trabalhos futuros, evitando re-tradução de segmentos idênticos.
#[async_trait]
pub trait TranslationMemory: Send + Sync + 'static {
    /// Busca uma tradução na TM por texto fonte exato (com contexto opcional)
    async fn lookup(
        &self,
        source_text: &str,
        source_lang: &Language,
        target_lang: &Language,
        context: Option<&str>,
    ) -> Result<Option<TranslationMemoryEntry>, TranslationMemoryError>;

    /// Busca múltiplas traduções na TM em batch (otimizado para evitar N+1 queries)
    /// Implementação padrão chama lookup individualmente; implementações concretas devem sobrescrever para otimizar.
    async fn lookup_batch(
        &self,
        source_texts: &[&str],
        source_lang: &Language,
        target_lang: &Language,
        context: Option<&str>,
    ) -> Result<Vec<Option<TranslationMemoryEntry>>, TranslationMemoryError> {
        let mut results = Vec::with_capacity(source_texts.len());
        for text in source_texts {
            results.push(self.lookup(text, source_lang, target_lang, context).await?);
        }
        Ok(results)
    }

    /// Armazena uma nova entrada na TM (ou atualiza se já existir)
    async fn store(&self, entry: &TranslationMemoryEntry) -> Result<(), TranslationMemoryError>;

    /// Busca entradas parciais (contains) para sugestão ao tradutor
    async fn search(
        &self,
        query: &str,
        source_lang: &Language,
        target_lang: &Language,
        limit: usize,
    ) -> Result<Vec<TranslationMemoryEntry>, TranslationMemoryError>;

    /// Importa conteúdo TMX para a TM
    async fn import_tmx(
        &self,
        tmx_content: &str,
        source_lang: &Language,
        target_lang: &Language,
    ) -> Result<usize, TranslationMemoryError>;

    /// Exporta toda a TM para formato TMX
    async fn export_tmx(
        &self,
        source_lang: &Language,
        target_lang: &Language,
    ) -> Result<String, TranslationMemoryError>;
}

/// Erro da memória de tradução
#[derive(Debug, thiserror::Error)]
pub enum TranslationMemoryError {
    #[error("TM entry not found: {0}")]
    NotFound(String),

    #[error("TM storage error: {0}")]
    Storage(String),

    #[error("TM import error: {0}")]
    Import(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("UTF-8 error: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),

    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
}

/// Perfil de hardware detectado
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HardwareProfile {
    pub cpu_cores: usize,
    pub ram_gb: f32,
    pub gpu: Option<GpuInfo>,
    pub platform: String,
    pub arch: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GpuInfo {
    pub name: String,
    pub vram_gb: f32,
    pub cuda: bool,
    pub metal: bool,
    pub vulkan: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityTier {
    Draft,
    Good,
    High,
    Premium,
}

/// Recomendação de modelo
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModelRecommendation {
    pub model_id: String,
    pub reason: String,
    pub estimated_speed: String, // "fast", "medium", "slow"
    pub estimated_ram_gb: f32,
    pub quality_tier: QualityTier,
    pub download_size_gb: f32,
    pub license: String,
}

/// Erro de modelos
#[derive(Debug, thiserror::Error)]
pub enum ModelsError {
    #[error("Model not found: {0}")]
    NotFound(String),

    #[error("Constraint violation: {0}")]
    Constraint(String),

    #[error("Download failed: {0}")]
    DownloadFailed(String),

    #[error("Insufficient resources: need {need}, have {have}")]
    InsufficientResources { need: String, have: String },

    #[error("License not accepted: {0}")]
    LicenseNotAccepted(String),

    #[error("Hardware detection failed: {0}")]
    HardwareDetectionFailed(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("UTF-8 error: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),

    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
}

/// Event sink para progresso, logs, etc.
#[async_trait]
pub trait EventSink: Send + Sync + 'static {
    async fn emit(&self, event: AppEvent);
}

/// Eventos da aplicação
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type")]
pub enum AppEvent {
    JobStarted { job_id: Uuid },
    JobProgress { job_id: Uuid, progress: JobProgress },
    JobPaused { job_id: Uuid },
    JobResumed { job_id: Uuid },
    JobCompleted { job_id: Uuid, report: ExportReport },
    JobFailed { job_id: Uuid, error: String },
    JobCancelled { job_id: Uuid },

    UnitTranslated { job_id: Uuid, unit_id: UnitId },
    UnitFlagged { job_id: Uuid, unit_id: UnitId, warnings: Vec<QaWarning> },
    UnitFailed { job_id: Uuid, unit_id: UnitId, error: String },

    ModelDownloading { model_id: String, progress: f32 },
    ModelDownloaded { model_id: String },
    ModelLoadError { model_id: String, error: String },

    Log { level: String, target: String, message: String },
}

// ============================================================================
// CASOS DE USO (Use Cases)
// ============================================================================

/// Importa livro e cria projeto
pub struct ImportBook {
    readers: Vec<Arc<dyn FormatReader + Send + Sync>>,
    repo: Arc<dyn ProjectRepository>,
}

impl ImportBook {
    pub fn new(readers: Vec<Arc<dyn FormatReader + Send + Sync>>, repo: Arc<dyn ProjectRepository>) -> Self {
        Self { readers, repo }
    }

    pub async fn execute(&self, file_path: &Path, project_name: Option<String>) -> Result<Project, AppError> {
        // Detecta formato
        let reader = self.detect_format(file_path).await?;
        let mut doc = reader.open(file_path).await?;

        // Cria projeto
        let name = project_name.unwrap_or_else(|| {
            file_path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Untitled")
                .to_string()
        });

        let mut project = Project::new(name, file_path.to_path_buf(), reader.id().0.to_string());

        // Extrai unidades (streaming)
        let mut units = Vec::new();
        while let Some(unit_result) = doc.units().next() {
            units.push(unit_result?);
        }

        // Cria job padrão
        let job_id = project.add_job(JobConfig::default());
        if let Some(job) = project.job_mut(&job_id) {
            job.add_units(units);
        }

        // Salva
        self.repo.save_project(&project).await?;

        Ok(project)
    }

    async fn detect_format(&self, path: &Path) -> Result<Arc<dyn FormatReader + Send + Sync>, AppError> {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let head = std::fs::read(path)?.into_iter().take(1024).collect::<Vec<_>>();

        let mut best = (Confidence::none(), None);
        for reader in &self.readers {
            let conf = reader.sniff(name, &head);
            if conf > best.0 {
                best = (conf, Some(reader.clone()));
            }
        }

        best.1.ok_or_else(|| AppError::UnsupportedFormat(format!("No reader for {}", name))).map(|r| r as Arc<dyn FormatReader + Send + Sync>)
    }
}

/// Planeja tradução (estima tempo, custo, valida config)
pub struct PlanTranslation<M: ModelCatalog> {
    catalog: Arc<M>,
}

impl<M: ModelCatalog> PlanTranslation<M> {
    pub fn new(catalog: Arc<M>) -> Self {
        Self { catalog }
    }

    pub async fn execute(&self, job: &Job) -> Result<TranslationPlan, AppError> {
        let profile = self.catalog.detect_hardware().await?;
        let recommendation = self.catalog.recommend_model(&profile, &job.config.lang_pair).await?;

        let total_units = job.units.len();
        let total_chars: usize = job.units.values().map(|u| u.text.raw.len()).sum();

        // Estimativa grosseira
        let tokens_estimate = total_chars / 3; // ~3-4 chars/token
        let time_per_1k_tokens = match recommendation.estimated_speed.as_str() {
            "fast" => 2.0,
            "medium" => 5.0,
            _ => 10.0,
        };
        let estimated_seconds = (tokens_estimate as f64 / 1000.0) * time_per_1k_tokens / job.config.max_parallel as f64;

        Ok(TranslationPlan {
            total_units,
            total_chars,
            estimated_tokens: tokens_estimate,
            estimated_time_secs: estimated_seconds as u64,
            recommended_model: recommendation,
            hardware_profile: profile,
            warnings: vec![],
        })
    }
}

/// Plano de tradução com estimativas
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TranslationPlan {
    pub total_units: usize,
    pub total_chars: usize,
    pub estimated_tokens: usize,
    pub estimated_time_secs: u64,
    pub recommended_model: ModelRecommendation,
    pub hardware_profile: HardwareProfile,
    pub warnings: Vec<String>,
}

// Job locking para evitar race conditions (lock por job usando DashMap)
static JOB_LOCKS: std::sync::LazyLock<dashmap::DashMap<Uuid, std::sync::Arc<tokio::sync::Mutex<()>>>> = std::sync::LazyLock::new(dashmap::DashMap::new);

/// Executa uma closure com lock exclusivo para um job específico (permite paralelismo entre jobs diferentes)
async fn with_job_lock<'a, R>(job_id: Uuid, f: impl FnOnce() -> std::pin::Pin<Box<dyn std::future::Future<Output = R> + Send + 'a>>) -> R
where
    R: Send,
{
    let mutex_arc = JOB_LOCKS
        .entry(job_id)
        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
        .value()
        .clone();
    
    let guard = mutex_arc.lock().await;
    f().await
}

/// Executa job de tradução
pub struct ExecuteJob<Q: pgl_domain::qa::QaChecking, Repo: ProjectRepository + TranslationMemory, E: EventSink> {
    provider: Arc<dyn TranslationProvider>,
    qa_checker: Arc<Q>,
    repo: Arc<Repo>,
    events: Arc<E>,
}

impl<Q, Repo, E> ExecuteJob<Q, Repo, E>
where
    Q: pgl_domain::qa::QaChecking,
    Repo: ProjectRepository + TranslationMemory,
    E: EventSink,
{
    pub fn new(provider: Arc<dyn TranslationProvider>, qa_checker: Arc<Q>, repo: Arc<Repo>, events: Arc<E>) -> Self {
        Self { provider, qa_checker, repo, events }
    }

    pub async fn execute(&self, job_id: Uuid) -> Result<(), AppError> {
        // Usa lock por job com callback pattern
        with_job_lock(job_id, || -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), AppError>> + Send>> {
            Box::pin(async move {
                let mut job = self.repo.load_job(&job_id).await?
                    .ok_or(AppError::JobNotFound(job_id))?;

                if !matches!(job.state, JobState::Created | JobState::Paused) {
                    return Err(AppError::Validation("Job cannot be started".into()));
                }

                job.start();
                self.repo.save_job(&job, &job.project_id).await?;
                self.events.emit(AppEvent::JobStarted { job_id }).await;

                // Loop de processamento em lotes
                let mut batches_processed = 0usize;
                const SAVE_JOB_EVERY_N_BATCHES: usize = 10;
                
                while job.can_resume() {
                    job.update_progress();
                    batches_processed += 1;
                    
                    // Salva job periodicamente (a cada N batches) para reduzir I/O
                    if batches_processed % SAVE_JOB_EVERY_N_BATCHES == 0 {
                        self.repo.save_job(&job, &job.project_id).await?;
                    }
                    self.events.emit(AppEvent::JobProgress { job_id, progress: job.progress.clone() }).await;

                    let batch = job.pending_units(job.config.batch_size);
                    if batch.is_empty() { break; }

                    let lang_pair = job.config.lang_pair.clone();
                    let glossary = job.config.glossary.clone();
                    let enable_qa = job.config.enable_qa;
                    let job_id = job.id;

                    // Coletar dados das unidades (clonar para liberar o borrow imutável de job)
                    let unit_data: Vec<(UnitId, String)> = batch.iter()
                        .map(|u| (u.id, u.text.raw.clone()))
                        .collect();

                    // Batch lookup na TM - uma única query para todas as unidades do batch
                    let source_texts: Vec<&str> = unit_data.iter().map(|(_, t)| t.as_str()).collect();
                    let tm_results = self.repo.lookup_batch(
                        &source_texts,
                        &lang_pair.source,
                        &lang_pair.target,
                        None,
                    ).await.unwrap_or_else(|_| vec![None; source_texts.len()]);

                    // Separa unidades que têm match na TM das que precisam de tradução pelo provedor
                    let mut tm_hits: Vec<(UnitId, String)> = Vec::new();
                    let mut provider_unit_ids: Vec<UnitId> = Vec::new();

                    for ((unit_id, _), tm_match) in unit_data.into_iter().zip(tm_results.into_iter()) {
                        if let Some(tm_entry) = tm_match {
                            tm_hits.push((unit_id, tm_entry.target_text.clone()));
                        } else {
                            provider_unit_ids.push(unit_id);
                        }
                    }

                    // Aplica traduções da TM diretamente
                    for (unit_id, target_text) in &tm_hits {
                        if let Some(u) = job.unit_mut(unit_id) {
                            u.apply_translation(pgl_domain::MarkedText::new(target_text.clone()))?;
                            if enable_qa {
                                let qa_result = self.qa_checker.check(u, &lang_pair, glossary.as_ref());
                                if !qa_result.passed {
                                    if qa_result.has_errors {
                                        u.fail();
                                    } else {
                                        u.flag(qa_result.warnings.clone());
                                    }
                                }
                            }
                            self.repo.save_unit(u, &job_id).await?;
                            self.events.emit(AppEvent::UnitTranslated { job_id, unit_id: *unit_id }).await;
                        }
                    }

                    // Se há unidades para traduzir pelo provedor, prepara a requisição
                    if !provider_unit_ids.is_empty() {
                        // Coletar as unidades completas para o provedor
                        let provider_units: Vec<Unit> = provider_unit_ids.iter()
                            .filter_map(|uid| job.units.get(uid).cloned())
                            .collect();

                        let req = TranslateRequest {
                            units: provider_units.iter().map(|u| u.clone()).collect(),
                            lang_pair: lang_pair.clone(),
                            glossary: glossary.clone(),
                            style_guide: job.config.style_guide.clone(),
                            context: self.build_context(&job, &provider_units.iter().collect::<Vec<_>>()).await,
                            model_id: Some(job.config.model_id.clone()),
                            temperature: Some(job.config.temperature),
                            max_tokens: Some(job.config.max_tokens),
                        };

                        // Tradução
                        let response = match self.provider.translate(req).await {
                            Ok(r) => r,
                            Err(e) => {
                                // Marca unidades como falhadas
                                for unit_id in &provider_unit_ids {
                                    if let Some(u) = job.unit_mut(unit_id) {
                                        u.fail();
                                    }
                                }
                                self.repo.save_job(&job, &job.project_id).await?;
                                return Err(AppError::Provider(e));
                            }
                        };

                        // Aplica traduções do provedor e armazena na TM
                        for trans in response.translations {
                            if let Some(unit) = job.unit_mut(&trans.unit_id) {
                                unit.apply_translation(trans.translated_text.clone())?;

                                // Busca o texto fonte da unidade para armazenar na TM
                                let source_text = unit.text.raw.clone();

                                // Armazena na TM para reaproveitamento futuro
                                let tm_entry = TranslationMemoryEntry::new(
                                    source_text,
                                    trans.translated_text.raw.clone(),
                                    lang_pair.source.clone(),
                                    lang_pair.target.clone(),
                                    None,
                                    1.0,
                                );
                                self.repo.store(&tm_entry).await.ok();

                                // QA
                                if enable_qa {
                                    let qa_result = self.qa_checker.check(unit, &lang_pair, glossary.as_ref());
                                    if !qa_result.passed {
                                        if qa_result.has_errors {
                                            unit.fail();
                                        } else {
                                            unit.flag(qa_result.warnings.clone());
                                        }
                                    }
                                }

                                self.repo.save_unit(unit, &job_id).await?;
                                self.events.emit(AppEvent::UnitTranslated { job_id, unit_id: trans.unit_id }).await;
                            }
                        }
                    }

                    // Pequena pausa para não saturar
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }

                // Verifica se completou
                let has_pending = job.units.values().any(|u| matches!(u.state, UnitState::Pending));
                let has_failed = job.units.values().any(|u| matches!(u.state, UnitState::Failed));
                
                if !has_pending {
                    if has_failed {
                        // Job tem unidades falhadas - marca como falhado
                        let failed_count = job.units.values().filter(|u| matches!(u.state, UnitState::Failed)).count();
                        job.fail(format!("{} unit(s) failed during translation", failed_count));
                    } else {
                        // Exporta - sucesso total
                        // (implementar exportação aqui)
                        job.complete(ExportReport {
                            output_path: "".into(),
                            format: OutputFormat::SameAsSource,
                            units_processed: job.units.len(),
                            units_with_warnings: job.units.values().filter(|u| u.state == UnitState::Flagged).count(),
                            units_failed: 0,
                            output_size: 0,
                            export_time_ms: 0,
                            warnings: vec![],
                        });
                    }
                }

                self.repo.save_job(&job, &job.project_id).await?;
                let export_report = job.export_report.clone().unwrap_or_else(|| ExportReport {
                    output_path: String::new(),
                    format: OutputFormat::SameAsSource,
                    units_processed: job.units.len(),
                    units_with_warnings: job.units.values().filter(|u| u.state == UnitState::Flagged).count(),
                    units_failed: job.units.values().filter(|u| u.state == UnitState::Failed).count(),
                    output_size: 0,
                    export_time_ms: 0,
                    warnings: vec![],
                });
                self.events.emit(AppEvent::JobCompleted {
                    job_id,
                    report: export_report,
                }).await;

                Ok(())
            })
        })
        .await
    }

    async fn build_context(&self, job: &Job, batch: &[&Unit]) -> Option<String> {
        // Resumo rolante da seção atual
        if let Some(section) = batch.first().map(|u| u.section) {
            let section_units: Vec<_> = job.units.values()
                .filter(|u| u.section == section)
                .map(|u| u.text.raw.clone())
                .take(5)
                .collect();
            if !section_units.is_empty() {
                return Some(format!("Section context: {}", section_units.join(" | ")));
            }
        }
        None
    }
}

/// QA Checker trait (definido no domínio)
pub use pgl_domain::qa::QaChecking as QaCheckerTrait;

/// Alias for backward compatibility
pub type QaChecker = dyn pgl_domain::qa::QaChecking;

/// Revisa unidade manualmente
pub struct ReviewUnit<Repo: crate::ProjectRepository> {
    repo: Arc<Repo>,
}

impl<Repo: crate::ProjectRepository> ReviewUnit<Repo> {
    pub fn new(repo: Arc<Repo>) -> Self {
        Self { repo }
    }

    pub async fn approve(&self, unit_id: UnitId) -> Result<(), AppError> {
        let mut unit = self.repo.load_unit(&unit_id).await?
            .ok_or(AppError::Validation("Unit not found".into()))?;
        unit.mark_reviewed();
        let job_id = unit.job_id;
        self.repo.save_unit(&unit, &job_id).await?;
        Ok(())
    }

    pub async fn edit(&self, unit_id: UnitId, new_translation: MarkedText) -> Result<(), AppError> {
        let mut unit = self.repo.load_unit(&unit_id).await?
            .ok_or(AppError::Validation("Unit not found".into()))?;
        unit.apply_translation(new_translation)?;
        unit.mark_reviewed();
        let job_id = unit.job_id;
        self.repo.save_unit(&unit, &job_id).await?;
        Ok(())
    }

    pub async fn retraduze(&self, unit_id: UnitId) -> Result<(), AppError> {
        let result: Result<Option<Unit>, StorageError> = self.repo.load_unit(&unit_id).await;
        let mut unit = result?
            .ok_or_else(|| AppError::Validation("Unit not found".into()))?;
        unit.reset();
        let job_id = unit.job_id;
        self.repo.save_unit(&unit, &job_id).await?;
        Ok(())
    }
}

/// Exporta livro traduzido
pub struct ExportBook<W: FormatWriter, Repo: ProjectRepository> {
    writers: Vec<Arc<W>>,
    repo: Arc<Repo>,
}

impl<W: FormatWriter, Repo: ProjectRepository> ExportBook<W, Repo> {
    pub fn new(writers: Vec<Arc<W>>, repo: Arc<Repo>) -> Self {
        Self { writers, repo }
    }

    pub async fn execute(&self, job_id: Uuid, options: ExportOptions) -> Result<ExportReport, AppError> {
        let mut job = self.repo.load_job(&job_id).await?
            .ok_or(AppError::JobNotFound(job_id))?;

        // Find the project that contains this job to get the source file
        let project = self.repo.find_project_for_job(&job_id).await?
            .ok_or_else(|| AppError::Validation("Project not found for job".into()))?;

        // Carrega unidades do banco e preenche o job para o lookup de exportação
        // (todos os estados, para incluir unidades traduzidas, revisadas, flagged, etc.)
        let all_states = [
            UnitState::Pending,
            UnitState::Translated,
            UnitState::Flagged,
            UnitState::Reviewed,
            UnitState::Failed,
            UnitState::Skipped,
        ];
        let units = self.repo.load_units(&job_id, &all_states).await
            .unwrap_or_default();
        for unit in units {
            job.units.insert(unit.id, unit);
        }

        // Encontra writer apropriado usando o formato do arquivo source (do projeto)
        let source_format = &project.source_format;
        let writer = self.writers.iter()
            .find(|w| w.id().0 == source_format.as_str())
            .ok_or_else(|| AppError::UnsupportedFormat("No writer for format".into()))?;

        // Constrói lookup de traduções
        let lookup = JobTranslationLookup { job: &job };

        // Determina caminho de saída
        let source_path = project.source_file.clone();
        let output_path = options.output_path.clone().unwrap_or_else(|| {
            // Gera nome de saída baseado no arquivo original
            let mut output = project.source_file.clone();
            output.set_extension(options.output_format.default_extension());
            output
        });

        // Exporta
        let report = writer.write(&source_path, &lookup, &options, &output_path).await?;

        Ok(report)
    }
}

pub struct JobTranslationLookup<'a> {
    pub job: &'a Job,
}

impl<'a> TranslationLookup for JobTranslationLookup<'a> {
    fn get(&self, unit_id: &UnitId) -> Option<MarkedText> {
        self.job.units.get(unit_id)?.translation.clone()
    }

    fn get_section(&self, section: &SectionId) -> Vec<(UnitId, MarkedText)> {
        self.job.units.iter()
            .filter(|(_, u)| u.section == *section && u.translation.is_some())
            .filter_map(|(id, u)| u.translation.as_ref().map(|t| (*id, t.clone())))
            .collect()
    }

    fn all_with_refs(&self) -> Vec<(SourceRef, MarkedText)> {
        self.job.units
            .iter()
            .filter(|(_, u)| u.translation.is_some())
            .filter_map(|(_, u)| u.translation.as_ref().map(|t| (u.source_ref.clone(), t.clone())))
            .collect()
    }
}

// Factory para criar readers/writers (registro único)
pub mod registry {
    use super::*;
    use std::sync::Arc;

    pub struct FormatRegistry {
        readers: Vec<Arc<dyn FormatReader + Send + Sync>>,
        writers: Vec<Arc<dyn FormatWriter + Send + Sync>>,
    }

    impl FormatRegistry {
        pub fn new() -> Self {
            Self { readers: Vec::new(), writers: Vec::new() }
        }

        pub fn register_reader(&mut self, reader: Arc<dyn FormatReader + Send + Sync>) {
            self.readers.push(reader);
        }

        pub fn register_writer(&mut self, writer: Arc<dyn FormatWriter + Send + Sync>) {
            self.writers.push(writer);
        }

        pub fn readers(&self) -> &[Arc<dyn FormatReader + Send + Sync>] { &self.readers }
        pub fn writers(&self) -> &[Arc<dyn FormatWriter + Send + Sync>] { &self.writers }

        pub fn find_reader(&self, path: &Path) -> Option<Arc<dyn FormatReader + Send + Sync>> {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let head = std::fs::read(path).ok()?.into_iter().take(1024).collect::<Vec<_>>();

            self.readers.iter()
                .max_by_key(|r| r.sniff(name, &head))
                .cloned()
        }
    }

    impl Default for FormatRegistry {
        fn default() -> Self {
            Self::new()
        }
    }
}
/// PromptBuilder - Builder compartilhado para prompts de tradução
/// 
/// Elimina duplicação de lógica de prompt entre providers (OpenAI, Ollama, Embedded)
pub mod prompt {
    use pgl_domain::{TranslateRequest, Glossary, StyleGuide, Language, Unit, UnitKind};
    use std::fmt::Write;

    /// Configuração do estilo do prompt
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum PromptStyle {
        /// Estilo OpenAI (ChatML: system + user)
        OpenAI,
        /// Estilo Ollama (prompt único com roles)
        Ollama,
        /// Estilo Embedded/Llama (formato ### System/### User/### Assistant)
        Embedded,
    }

    /// Builder para prompts de tradução
    pub struct PromptBuilder {
        req: TranslateRequest,
        style: PromptStyle,
        include_segment_types: bool,
        include_confidence: bool,
    }

    impl PromptBuilder {
        pub fn new(req: TranslateRequest, style: PromptStyle) -> Self {
            Self {
                req,
                style,
                include_segment_types: true,
                include_confidence: false,
            }
        }

        pub fn include_segment_types(mut self, val: bool) -> Self {
            self.include_segment_types = val;
            self
        }

        pub fn include_confidence(mut self, val: bool) -> Self {
            self.include_confidence = val;
            self
        }

        /// Constrói o system prompt
        pub fn build_system_prompt(&self) -> String {
            let mut parts = Vec::new();

            // Header
            match self.style {
                PromptStyle::OpenAI => {
                    parts.push(format!(
                        "You are a professional translator. Translate from {} to {}.",
                        self.req.lang_pair.source, self.req.lang_pair.target
                    ));
                }
                PromptStyle::Ollama => {
                    parts.push(format!(
                        "You are a professional translator. Translate from {} to {}.",
                        self.req.lang_pair.source, self.req.lang_pair.target
                    ));
                }
                PromptStyle::Embedded => {
                    parts.push(format!(
                        "### System:\nYou are a professional translator. Translate from {} to {}.\n",
                        self.req.lang_pair.source, self.req.lang_pair.target
                    ));
                }
            }

            // Rules
            let rules = match self.style {
                PromptStyle::Embedded => "Rules:\n1. Preserve all markup placeholders exactly (e.g., ⟦1⟧...⟦/1⟧)\n2. Maintain the same formatting, numbers, dates, and proper nouns\n3. Do not add explanations, only the translation\n",
                _ => "Rules:\n1. Preserve all markup placeholders exactly (e.g., ⟦1⟧...⟦/1⟧)\n2. Maintain the same formatting, numbers, dates, and proper nouns\n3. Do not add explanations, only the translation\n4. Match the tone and style of the original.",
            };
            parts.push(rules.into());

            // Glossary
            if let Some(glossary) = &self.req.glossary {
                parts.push("\nGlossary (MUST follow):".into());
                for entry in glossary.terms_sorted() {
                    if entry.do_not_translate {
                        let msg = match self.style {
                            PromptStyle::OpenAI => format!("- '{}' → DO NOT TRANSLATE (keep as '{}')", entry.source_term, entry.source_term),
                            _ => format!("- '{}' → DO NOT TRANSLATE", entry.source_term),
                        };
                        parts.push(msg);
                    } else {
                        parts.push(format!("- '{}' → '{}'", entry.source_term, entry.target_term));
                    }
                }

        }

        // Style guide
        if let Some(style) = &self.req.style_guide {
            parts.push("\nStyle Guide:".into());
            parts.push(style.to_system_prompt());
        }

        // Context
        if let Some(ctx) = &self.req.context {
            parts.push(format!("\nContext: {}", ctx));
        }

        // Join based on style
        match self.style {
            PromptStyle::OpenAI => parts.join("\n"),
            PromptStyle::Ollama => parts.join("\n"),
            PromptStyle::Embedded => parts.join(""),
        }
    }

    /// Constrói o user prompt
    pub fn build_user_prompt(&self) -> String {
        let mut parts = Vec::new();

        match self.style {
            PromptStyle::OpenAI => {
                parts.push(format!("Translate the following {} segments:", self.req.units.len()));
            }
            PromptStyle::Ollama => {
                parts.push("Segments to translate:".into());
            }
            PromptStyle::Embedded => {
                parts.push("\n### User:\nTranslate the following segments:\n".into());
            }
        }

        for (i, unit) in self.req.units.iter().enumerate() {
            let segment_header = match self.style {
                PromptStyle::OpenAI => format!("\n--- Segment {} (ID: {}) ---", i + 1, unit.id),
                PromptStyle::Ollama => format!("\n--- Segment {} ---", i + 1),
                PromptStyle::Embedded => format!("\n--- Segment {} ---\nType: {:?}\nText: {}", i + 1, unit.kind, unit.text.raw),
            };
            parts.push(segment_header);

            if self.include_segment_types && self.style != PromptStyle::Embedded {
                parts.push(format!("Type: {:?}", unit.kind));
            }

            parts.push(format!("Text: {}", unit.text.raw));
        }

        // Instruction
        let instruction = match self.style {
            PromptStyle::OpenAI => "\n\nReturn JSON with translations array matching the segment order.",
            PromptStyle::Ollama => "\n\nReturn ONLY a JSON object with 'translations' array of objects with 'translated_text' and optional 'confidence' fields.",
            PromptStyle::Embedded => "\n\n### Assistant:\nReturn ONLY a JSON object with 'translations' array of objects with 'translated_text' and optional 'confidence' fields.",
        };
        parts.push(instruction.into());

        // Join based on style
        match self.style {
            PromptStyle::OpenAI => parts.join("\n"),
            PromptStyle::Ollama => parts.join("\n"),
            PromptStyle::Embedded => parts.join(""),
        }
    }

    /// Constrói prompt completo (system + user)
    pub fn build(&self) -> (String, String) {
        let system = self.build_system_prompt();
        let user = self.build_user_prompt();
        (system, user)
    }

    /// Constrói prompt único (para Ollama/Embedded)
    pub fn build_single(&self) -> String {
        match self.style {
            PromptStyle::OpenAI => self.build_user_prompt(), // OpenAI usa system + user separados
            PromptStyle::Ollama => {
                let mut parts = Vec::new();
                parts.push(self.build_system_prompt());
                parts.push(self.build_user_prompt());
                parts.join("\n\n")
            }
            PromptStyle::Embedded => {
                let mut parts = Vec::new();
                parts.push(self.build_system_prompt());
                parts.push(self.build_user_prompt());
                parts.join("")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pgl_domain::{Language, LangPair, Glossary, TranslateRequest, Unit, UnitId, UnitKind, MarkedText, SourceRef, SectionId};
    use uuid::Uuid;

    fn make_test_request() -> TranslateRequest {
        let lang_pair = LangPair {
            source: Language::new("en"),
            target: Language::new("pt"),
        };
        let mut req = TranslateRequest {
            units: vec![
                Unit::new(
                    SourceRef { internal_path: "test.xhtml".into(), selector: "//p[1]".into(), offset: None, length: None },
                    UnitKind::Paragraph,
                    MarkedText::new("Hello world"),
                    pgl_domain::SectionId::new(),
                    Uuid::nil(),
                ),
            ],
            lang_pair,
            glossary: None,
            style_guide: None,
            context: None,
            model_id: None,
            temperature: None,
            max_tokens: None,
        };
        
        // Add glossary
        let mut glossary = Glossary::new(Language::new("en"), Language::new("pt"));
        glossary.add_entry(pgl_domain::GlossaryEntry {
            source_term: "Hello".into(),
            target_term: "Olá".into(),
            context: None,
            category: Some("greeting".into()),
            case_sensitive: false,
            do_not_translate: false,
            priority: 80,
        });
        req.glossary = Some(glossary);
        
        req
    }

    #[test]
    fn prompt_builder_openai() {
        let req = make_test_request();
        let builder = PromptBuilder::new(req, PromptStyle::OpenAI);
        let (system, user) = builder.build();
        
        assert!(system.contains("You are a professional translator"));
        assert!(system.contains("en to pt"));
        assert!(system.contains("Glossary"));
        assert!(system.contains("Hello"));
        assert!(system.contains("Olá"));
        assert!(user.contains("Hello world"));
        assert!(user.contains("Return JSON"));
    }

    #[test]
    fn prompt_builder_ollama() {
        let req = make_test_request();
        let builder = PromptBuilder::new(req, PromptStyle::Ollama);
        let prompt = builder.build_single();
        
        assert!(prompt.contains("professional translator"));
        assert!(prompt.contains("Glossary"));
        assert!(prompt.contains("Hello"));
        assert!(prompt.contains("Olá"));
        assert!(prompt.contains("Return ONLY a JSON"));
    }

    #[test]
    fn prompt_builder_embedded() {
        let req = make_test_request();
        let builder = PromptBuilder::new(req, PromptStyle::Embedded);
        let prompt = builder.build_single();
        
        assert!(prompt.contains("### System:"));
        assert!(prompt.contains("### User:"));
        assert!(prompt.contains("### Assistant:"));
        assert!(prompt.contains("Glossary"));
    }
}
}