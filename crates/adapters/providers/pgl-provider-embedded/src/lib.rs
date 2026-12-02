//! Provedor embutido via llama.cpp (processo separado pgl-engine)
//! Comunica com o pgl-engine via JSON-RPC sobre stdin/stdout.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(clippy::all, clippy::pedantic, clippy::nursery, clippy::cargo)]

use pgl_app::{TranslationProvider, ProviderError, Capabilities, TranslateRequest, TranslateResponse, ModelInfo, TokenUsage, UnitTranslation};
use pgl_domain::{UnitId, MarkedText, LangPair, Language, Glossary, StyleGuide, Unit};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tracing::{error, info, warn};

/// Configuração do provedor embutido
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddedConfig {
    pub model_path: String,
    pub engine_path: String, // Caminho para o binário pgl-engine
    pub n_gpu_layers: i32,
    pub n_ctx: u32,
    pub n_batch: u32,
    pub n_threads: i32,
    pub use_metal: bool,
    pub use_cuda: bool,
    pub seed: u32,
    pub f16_kv: bool,
    pub logits_all: bool,
    pub embedding: bool,
}

impl Default for EmbeddedConfig {
    fn default() -> Self {
        Self {
            model_path: String::new(),
            engine_path: "pgl-engine".into(),
            n_gpu_layers: -1, // Auto
            n_ctx: 8192,
            n_batch: 512,
            n_threads: num_cpus::get() as i32,
            use_metal: cfg!(target_os = "macos"),
            use_cuda: false,
            seed: 0xC0FFEEu32,
            f16_kv: true,
            logits_all: false,
            embedding: false,
        }
    }
}

/// Requisição JSON-RPC
#[derive(Serialize)]
struct JsonRpcRequest {
    jsonrpc: String,
    method: String,
    params: Value,
    id: u64,
}

/// Resposta JSON-RPC
#[derive(Deserialize)]
struct JsonRpcResponse {
    jsonrpc: String,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<JsonRpcError>,
    id: Value,
}

/// Erro JSON-RPC
#[derive(Deserialize)]
struct JsonRpcError {
    code: i32,
    message: String,
}

/// Resposta de tradução parseada
#[derive(Deserialize)]
struct TranslationResponseParsed {
    translations: Vec<TranslationItem>,
}

#[derive(Deserialize)]
struct TranslationItem {
    translated_text: String,
    confidence: Option<f32>,
}

/// Cliente JSON-RPC para o pgl-engine
struct EngineClient {
    child: Option<std::process::Child>,
    stdin_writer: Option<Box<dyn Write + Send>>,
    stdout_reader: Option<Box<dyn BufRead + Send>>,
    next_id: Mutex<u64>,
}

impl EngineClient {
    fn new(config: &EmbeddedConfig) -> Result<Self, ProviderError> {
        info!("Starting pgl-engine: {}", config.engine_path);

        let mut child = Command::new(&config.engine_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| ProviderError::Provider(format!("Failed to start pgl-engine: {}", e)))?;

        let stdin_writer = child.stdin.take()
            .ok_or_else(|| ProviderError::Provider("Failed to capture stdin".into()))?;
        let stdout_reader = child.stdout.take()
            .ok_or_else(|| ProviderError::Provider("Failed to capture stdout".into()))?;

        Ok(Self {
            child: Some(child),
            stdin_writer: Some(Box::new(std::io::BufWriter::new(stdin_writer))),
            stdout_reader: Some(Box::new(std::io::BufReader::new(stdout_reader))),
            next_id: Mutex::new(1),
        })
    }

    fn send_request(&mut self, method: &str, params: Value) -> Result<Value, ProviderError> {
        let id = {
            let mut next = self.next_id.lock().unwrap();
            let id = *next;
            *next += 1;
            id
        };

        let req = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            method: method.into(),
            params,
            id,
        };

        let req_json = serde_json::to_string(&req)
            .map_err(|e| ProviderError::Provider(format!("Failed to serialize request: {}", e)))?;

        let writer = self.stdin_writer.as_mut()
            .ok_or_else(|| ProviderError::Provider("Engine stdin not available".into()))?;
        writeln!(writer, "{}", req_json)
            .map_err(|e| ProviderError::Provider(format!("Failed to write request: {}", e)))?;
        writer.flush()
            .map_err(|e| ProviderError::Provider(format!("Failed to flush: {}", e)))?;

        let reader = self.stdout_reader.as_mut()
            .ok_or_else(|| ProviderError::Provider("Engine stdout not available".into()))?;

        let mut line = String::new();
        reader.read_line(&mut line)
            .map_err(|e| ProviderError::Provider(format!("Failed to read response: {}", e)))?;

        let resp: JsonRpcResponse = serde_json::from_str(&line.trim())
            .map_err(|e| ProviderError::Provider(format!("Failed to parse response: {}", e)))?;

        if let Some(err) = resp.error {
            return Err(ProviderError::Provider(format!("Engine error ({}): {}", err.code, err.message)));
        }

        resp.result.ok_or_else(|| ProviderError::Provider("Engine returned no result".into()))
    }
}

/// Provedor embutido (llama.cpp via pgl-engine)
pub struct EmbeddedProvider {
    config: EmbeddedConfig,
    client: Mutex<Option<EngineClient>>,
    model_loaded: Mutex<bool>,
}

impl EmbeddedProvider {
    pub fn new(config: EmbeddedConfig) -> Result<Self, ProviderError> {
        Ok(Self {
            config,
            client: Mutex::new(None),
            model_loaded: Mutex::new(false),
        })
    }

    pub fn with_model_path(mut self, path: impl Into<String>) -> Self {
        self.config.model_path = path.into();
        self
    }

    fn load_model(&self) -> Result<(), ProviderError> {
        let mut client = self.client.lock().unwrap();
        if client.is_none() {
            *client = Some(EngineClient::new(&self.config)?);
        }
        let client: &mut EngineClient = (&mut *client).as_mut().unwrap();

        let params = serde_json::json!({
            "model_path": self.config.model_path,
            "n_gpu_layers": self.config.n_gpu_layers,
            "n_ctx": self.config.n_ctx,
            "n_batch": self.config.n_batch,
            "n_threads": self.config.n_threads,
            "use_metal": self.config.use_metal,
            "use_cuda": self.config.use_cuda,
            "seed": self.config.seed,
            "f16_kv": self.config.f16_kv,
            "logits_all": self.config.logits_all,
        });

        client.send_request("load_model", params)?;
        *self.model_loaded.lock().unwrap() = true;
        info!("Model loaded via pgl-engine: {}", self.config.model_path);
        Ok(())
    }

    fn translate_via_engine(&self, req: TranslateRequest) -> Result<TranslateResponse, ProviderError> {
        // Carrega o modelo se necessário (fora do lock do client para evitar deadlock)
        if !*self.model_loaded.lock().unwrap() {
            self.load_model()?;
        }

        let mut client = self.client.lock().unwrap();
        if client.is_none() {
            *client = Some(EngineClient::new(&self.config)?);
        }
        let client: &mut EngineClient = (&mut *client).as_mut().unwrap();

        let params = serde_json::to_value(&req)
            .map_err(|e| ProviderError::Provider(format!("Failed to serialize request: {}", e)))?;

        let start = std::time::Instant::now();
        let result = client.send_request("translate", params)?;
        let latency_ms = start.elapsed().as_millis() as u64;

        // Parse da resposta de tradução
        let response: TranslateResponseParsed = serde_json::from_value(result)
            .map_err(|e| ProviderError::Provider(format!("Invalid translate response: {}", e)))?;

        let translations: Vec<UnitTranslation> = response.translations.into_iter().enumerate().map(|(i, t)| {
            let unit_id = req.units.get(i).map(|u| u.id).unwrap_or_else(UnitId::new);
            UnitTranslation {
                unit_id,
                translated_text: MarkedText::new(t.translated_text),
                confidence: t.confidence,
                qa_warnings: Vec::new(),
            }
        }).collect();

        let prompt_tokens: usize = response.prompt_tokens.unwrap_or(0);
        let completion_tokens: usize = response.completion_tokens.unwrap_or(0);

        Ok(TranslateResponse {
            translations,
            tokens_used: Some(TokenUsage {
                prompt_tokens,
                completion_tokens,
                total_tokens: prompt_tokens + completion_tokens,
            }),
            latency_ms,
            model_used: self.config.model_path.clone(),
        })
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            max_context_tokens: self.config.n_ctx as usize,
            supported_languages: vec![
                Language::new("en"), Language::new("pt"), Language::new("pt-BR"),
                Language::new("es"), Language::new("fr"), Language::new("de"),
                Language::new("it"), Language::new("ja"), Language::new("ko"),
                Language::new("zh"), Language::new("ru"), Language::new("ar"),
            ],
            is_local: true,
            supports_streaming: true,
            supports_glossary: true,
            default_model: Some(self.config.model_path.clone()),
        }
    }
}

/// Resposta de tradução do engine
#[derive(Deserialize)]
struct TranslateResponseParsed {
    translations: Vec<EngineTranslationItem>,
    #[serde(default)]
    prompt_tokens: Option<usize>,
    #[serde(default)]
    completion_tokens: Option<usize>,
}

#[derive(Deserialize)]
struct EngineTranslationItem {
    translated_text: String,
    #[serde(default)]
    confidence: Option<f32>,
}

#[async_trait]
impl TranslationProvider for EmbeddedProvider {
    fn capabilities(&self) -> Capabilities {
        self.capabilities()
    }

    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse, ProviderError> {
        self.translate_via_engine(req)
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        let mut client = self.client.lock().unwrap();
        if client.is_none() {
            *client = Some(EngineClient::new(&self.config)?);
        }
        let client: &mut EngineClient = (&mut *client).as_mut().unwrap();

        client.send_request("health_check", serde_json::json!({}))?;
        Ok(())
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let mut client = self.client.lock().unwrap();
        if client.is_none() {
            *client = Some(EngineClient::new(&self.config)?);
        }
        let client: &mut EngineClient = (&mut *client).as_mut().unwrap();

        let result = client.send_request("list_models", serde_json::json!({}))?;
        let models: Vec<ModelInfo> = serde_json::from_value(result)
            .map_err(|e| ProviderError::Provider(format!("Invalid models list: {}", e)))?;
        Ok(models)
    }
}

impl Drop for EmbeddedProvider {
    fn drop(&mut self) {
        if let Ok(mut client) = self.client.lock() {
            if let Some(mut c) = client.take() {
                // Envia unload_model antes de fechar
                let _ = c.send_request("unload_model", serde_json::json!({}));
                // Fecha o processo
                if let Some(mut child) = c.child.take() {
                    let _ = child.kill();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_creation() {
        let provider = EmbeddedProvider::new(EmbeddedConfig::default());
        assert!(provider.is_ok());
    }

    #[test]
    fn prompt_building_is_in_engine() {
        // O build_prompt agora está no pgl-engine, não aqui
        // Este teste apenas verifica que o provider pode ser criado
        let provider = EmbeddedProvider::new(EmbeddedConfig::default());
        assert!(provider.is_ok());
    }

    #[test]
    fn capabilities_have_languages() {
        let provider = EmbeddedProvider::new(EmbeddedConfig::default()).unwrap();
        let caps = provider.capabilities();
        assert!(!caps.supported_languages.is_empty());
        assert!(caps.is_local);
    }
}