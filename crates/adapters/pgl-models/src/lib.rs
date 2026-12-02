//! Catálogo de modelos e detecção de hardware
//! Implementação parcial: detecção de hardware real via `sysinfo`,
//! download de modelos, listagem e remoção.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use pgl_app::{ModelCatalog, ModelsError, HardwareProfile, ModelRecommendation, ModelInfo, QualityTier, LangPair, Language};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sysinfo::System;
use futures_util::stream::StreamExt;

/// Configuração do catálogo de modelos
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogConfig {
    pub models_dir: PathBuf,
    pub catalog_url: String,
    pub auto_update: bool,
    pub verify_checksums: bool,
}

impl Default for CatalogConfig {
    fn default() -> Self {
        Self {
            models_dir: PathBuf::from("."),
            catalog_url: String::new(),
            auto_update: false,
            verify_checksums: false,
        }
    }
}

/// Entrada de um modelo instalado no catálogo local
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledModel {
    pub model_id: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub sha256: Option<String>,
}

/// Catálogo de modelos
pub struct ModelCatalogImpl {
    config: CatalogConfig,
    hardware_profile: Option<HardwareProfile>,
}

impl ModelCatalogImpl {
    pub fn new(config: CatalogConfig) -> Result<Self, ModelsError> {
        Ok(Self {
            config,
            hardware_profile: None,
        })
    }

    pub async fn initialize(&mut self) -> Result<(), ModelsError> {
        self.hardware_profile = Some(self.detect_hardware()?);
        // Garante que o diretório de modelos exista
        fs::create_dir_all(&self.config.models_dir)
            .map_err(|e| ModelsError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;
        Ok(())
    }

    /// Detecta hardware real usando `sysinfo`
    fn detect_hardware(&self) -> Result<HardwareProfile, ModelsError> {
        let mut sys = System::new_all();
        sys.refresh_all();

        let cpu_cores = sys.cpus().len();
        let ram_gb = sys.total_memory() as f32 / 1_024_000_000.0; // bytes -> GB

        let gpu = None;

        Ok(HardwareProfile {
            cpu_cores,
            ram_gb,
            gpu,
            platform: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
        })
    }

    /// Retorna o caminho completo para um modelo instalado
    fn model_path(&self, model_id: &str) -> PathBuf {
        self.config.models_dir.join(model_id)
    }

    /// Calcula o hash SHA-256 de um arquivo
    fn sha256_file(path: &Path) -> Result<String, std::io::Error> {
        let mut file = fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 8192];
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
        }
        Ok(format!("{:x}", hasher.finalize()))
    }

    /// Lista modelos instalados no diretório de modelos
    fn list_installed_models(&self) -> Result<Vec<InstalledModel>, ModelsError> {
        let mut models = Vec::new();
        if !self.config.models_dir.exists() {
            return Ok(models);
        }

        for entry in fs::read_dir(&self.config.models_dir)
            .map_err(|e| ModelsError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?
        {
            let entry = entry.map_err(|e| ModelsError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;
            let path = entry.path();
            if path.is_file() {
                let model_id = path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                let metadata = fs::metadata(&path)
                    .map_err(|e| ModelsError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;
                let size_bytes = metadata.len();
                let sha256 = if self.config.verify_checksums {
                    Self::sha256_file(&path).ok()
                } else {
                    None
                };
                models.push(InstalledModel { model_id, path, size_bytes, sha256 });
            }
        }

        Ok(models)
    }
}

#[async_trait]
impl ModelCatalog for ModelCatalogImpl {
    async fn detect_hardware(&self) -> Result<HardwareProfile, ModelsError> {
        if let Some(profile) = &self.hardware_profile {
            Ok(profile.clone())
        } else {
            self.detect_hardware()
        }
    }

    async fn recommend_model(&self, profile: &HardwareProfile, _lang_pair: &LangPair) -> Result<ModelRecommendation, ModelsError> {
        let (model_id, quality_tier, estimated_ram_gb, download_size_gb, reason, estimated_speed) = if profile.ram_gb >= 16.0 {
            (
                "translategemma-12b".into(),
                QualityTier::High,
                8.0,
                7.5,
                "GPU/RAM suficiente para modelo de 12B quantizado".into(),
                "medium",
            )
        } else if profile.ram_gb >= 8.0 {
            (
                "translategemma-4b".into(),
                QualityTier::Good,
                3.0,
                2.5,
                "RAM moderada, modelo de 4B quantizado".into(),
                "fast",
            )
        } else {
            (
                "nllb-200-distilled-600M".into(),
                QualityTier::Draft,
                1.5,
                1.2,
                "Hardware limitado, modelo MT leve".into(),
                "fast",
            )
        };

        Ok(ModelRecommendation {
            model_id,
            reason,
            estimated_speed: estimated_speed.into(),
            estimated_ram_gb,
            quality_tier,
            download_size_gb,
            license: "model-specific".into(),
        })
    }

    async fn download_model(
        &self,
        model_id: &str,
        progress: Arc<dyn Fn(u64, u64) + Send + Sync>,
    ) -> Result<ModelInfo, ModelsError> {
        // Monta a URL de download baseada no catálogo ou no model_id como URL direta
        let download_url = if model_id.starts_with("http://") || model_id.starts_with("https://") {
            model_id.to_string()
        } else if !self.config.catalog_url.is_empty() {
            format!("{}/{}", self.config.catalog_url.trim_end_matches('/'), model_id)
        } else {
            return Err(ModelsError::NotFound(format!(
                "No download URL for model '{}' and no catalog_url configured", model_id
            )));
        };

        let dest_path = self.model_path(model_id);

        // Se o modelo já existe, não baixa novamente (a menos que queira sobrescrever)
        if dest_path.exists() {
            return Err(ModelsError::Constraint(format!(
                "Model '{}' already installed at {}", model_id, dest_path.display()
            )));
        }

        // Cria diretório pai se necessário
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| ModelsError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;
        }

        // Faz download com reqwest
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .map_err(|e| ModelsError::DownloadFailed(e.to_string()))?;

        let response = client
            .get(&download_url)
            .send()
            .await
            .map_err(|e| ModelsError::DownloadFailed(e.to_string()))?;

        let total_size = response.content_length().unwrap_or(0);

        let mut file = fs::File::create(&dest_path)
            .map_err(|e| ModelsError::DownloadFailed(e.to_string()))?;

        let mut downloaded: u64 = 0;
        let mut stream = response.bytes_stream();

        while let Some(chunk_result) = stream.next().await {
            let chunk = chunk_result.map_err(|e| ModelsError::DownloadFailed(e.to_string()))?;
            file.write_all(&chunk)
                .map_err(|e| ModelsError::DownloadFailed(e.to_string()))?;
            downloaded += chunk.len() as u64;
            progress(downloaded, total_size);
        }

        file.flush()
            .map_err(|e| ModelsError::DownloadFailed(e.to_string()))?;
        drop(file);

        // Verifica checksum se solicitado
        if self.config.verify_checksums {
            let actual_hash = Self::sha256_file(&dest_path)
                .map_err(|e| ModelsError::DownloadFailed(e.to_string()))?;
            // Nota: o hash esperado deveria vir do catálogo; por enquanto apenas logamos
            tracing::info!("Model '{}' SHA-256: {}", model_id, actual_hash);
        }

        Ok(ModelInfo {
            id: model_id.to_string(),
            name: model_id.to_string(),
            languages: vec![Language::new("auto")],
            max_context: 8192,
            is_local: true,
            size_gb: Some(downloaded as f32 / 1_024_000_000.0),
            license: Some("model-specific".into()),
        })
    }

    async fn list_installed(&self) -> Result<Vec<ModelInfo>, ModelsError> {
        let models = self.list_installed_models()?;
        Ok(models
            .into_iter()
            .map(|m| ModelInfo {
                id: m.model_id.clone(),
                name: m.model_id,
                languages: vec![Language::new("auto")],
                max_context: 8192,
                is_local: true,
                size_gb: Some(m.size_bytes as f32 / 1_024_000_000.0),
                license: Some("model-specific".into()),
            })
            .collect())
    }

    async fn remove_model(&self, model_id: &str) -> Result<(), ModelsError> {
        let path = self.model_path(model_id);
        if !path.exists() {
            return Err(ModelsError::NotFound(format!(
                "Model '{}' not found at {}", model_id, path.display()
            )));
        }
        fs::remove_file(&path)
            .map_err(|e| ModelsError::DownloadFailed(e.to_string()))?;
        Ok(())
    }

    async fn get_model_path(&self, model_id: &str) -> Result<Option<PathBuf>, ModelsError> {
        let path = self.model_path(model_id);
        if path.exists() {
            Ok(Some(path))
        } else {
            Ok(None)
        }
    }
}