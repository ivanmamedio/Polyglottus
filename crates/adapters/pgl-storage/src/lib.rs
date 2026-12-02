//! Adaptador de armazenamento SQLite

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(clippy::all, clippy::pedantic, clippy::nursery, clippy::cargo)]

use pgl_app::{ProjectRepository, StorageError, Project, Job, Unit, UnitId, UnitState, ProjectSummary, JobSummary, Glossary, ExportOptions, TranslationMemoryEntry, TranslationMemoryError, TranslationMemory};
use pgl_domain::{Language, SectionId, LangPair};
use async_trait::async_trait;
use sqlx::{SqlitePool, Row};
use std::sync::Arc;
use std::path::{Path, PathBuf};
use uuid::Uuid;
use std::time::{SystemTime, UNIX_EPOCH};
use std::collections::HashMap;
use tracing::{info, debug};
use quick_xml::Reader;
use quick_xml::events::Event;

/// Repositório SQLite
pub struct SqliteRepository {
    pool: SqlitePool,
}

impl SqliteRepository {
    /// Cria novo repositório
    pub async fn new(db_path: &Path) -> Result<Self, StorageError> {
        // Garante diretório
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let db_url = format!("sqlite:{}?mode=rwc", db_path.display());
        let pool = SqlitePool::connect(&db_url).await
            .map_err(|e| StorageError::Sqlx(e.into()))?;

        // Executa migrações
        Self::run_migrations(&pool).await?;

        info!("Database initialized: {}", db_path.display());

        Ok(Self { pool })
    }

    async fn run_migrations(pool: &SqlitePool) -> Result<(), StorageError> {
        // Run migrations from embedded SQL
        // Use sqlx's built-in migration support for proper handling
        sqlx::migrate!("./migrations")
            .run(pool)
            .await
            .map_err(|e| StorageError::Migration(e.to_string()))?;
        Ok(())
    }

    fn system_time_to_i64(time: SystemTime) -> i64 {
        time.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
    }

    fn i64_to_system_time(secs: i64) -> SystemTime {
        UNIX_EPOCH + std::time::Duration::from_secs(secs as u64)
    }

    async fn save_project(&self, project: &Project) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await.map_err(|e| StorageError::Sqlx(e.into()))?;

        // Prepare all values upfront to avoid temporary value issues
        let fidelity_json = serde_json::to_string(&project.fidelity_report).unwrap();
        let export_json = serde_json::to_string(&project.export_options).unwrap();
        let metadata_json = serde_json::to_string(&project.metadata).unwrap();
        let detected_lang = project.detected_language.as_ref().map(|l| l.code());
        let created_at = Self::system_time_to_i64(project.created_at);
        let updated_at = Self::system_time_to_i64(project.updated_at);
        let id_str = project.id.to_string();
        let source_file_str = project.source_file.to_string_lossy().to_string();
        let source_format = &project.source_format;

        // Upsert project
        sqlx::query!(
            r#"
            INSERT INTO projects (id, name, source_file, source_format, detected_language, fidelity_report, export_options, created_at, updated_at, metadata)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                source_file = excluded.source_file,
                source_format = excluded.source_format,
                detected_language = excluded.detected_language,
                fidelity_report = excluded.fidelity_report,
                export_options = excluded.export_options,
                updated_at = excluded.updated_at,
                metadata = excluded.metadata
            "#,
            id_str,
            project.name,
            source_file_str,
            source_format,
            detected_lang,
            fidelity_json,
            export_json,
            created_at,
            updated_at,
            metadata_json,
        )
        .execute(&mut *tx)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        tx.commit().await.map_err(|e| StorageError::Sqlx(e.into()))?;
        Ok(())
    }

    async fn load_project(&self, id: &Uuid) -> Result<Option<Project>, StorageError> {
        let id_str = id.to_string();
        let row = sqlx::query!(
            "SELECT id, name, source_file, source_format, detected_language, fidelity_report, export_options, created_at, updated_at, metadata, global_glossary, global_style_guide FROM projects WHERE id = ?",
            id_str
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        if let Some(row) = row {
            // Load jobs for this project
            let project_id_str = id.to_string();
            let job_rows = sqlx::query!(
                "SELECT id, project_id, config, state, progress, fidelity_report, export_options, export_report, created_at, updated_at, started_at, completed_at FROM jobs WHERE project_id = ?",
                project_id_str
            )
            .fetch_all(&self.pool)
            .await
            .map_err(|e| StorageError::Sqlx(e.into()))?;

            let mut jobs = HashMap::new();
            for job_row in job_rows {
                let job = Job {
                    id: Uuid::parse_str(job_row.id.as_deref().unwrap_or("")).unwrap().into(),
                    project_id: Uuid::parse_str(job_row.project_id.as_ref()).unwrap().into(),
                    config: serde_json::from_str(&job_row.config).unwrap(),
                    state: serde_json::from_str(&job_row.state).unwrap(),
                    progress: serde_json::from_str(&job_row.progress).unwrap(),
                    fidelity_report: job_row.fidelity_report.as_deref().and_then(|s: &str| {
                        if s == "null" {
                            None
                        } else {
                            serde_json::from_str(s).ok()
                        }
                    }),
                    export_options: job_row.export_options.as_deref().and_then(|s: &str| {
                        if s == "null" {
                            None
                        } else {
                            serde_json::from_str(s).ok()
                        }
                    }),
                    export_report: job_row.export_report.as_deref().and_then(|s: &str| {
                        if s == "null" {
                            None
                        } else {
                            serde_json::from_str(s).ok()
                        }
                    }),
                    created_at: Self::i64_to_system_time(job_row.created_at),
                    updated_at: Self::i64_to_system_time(job_row.updated_at),
                    started_at: job_row.started_at.map(Self::i64_to_system_time),
                    completed_at: job_row.completed_at.map(Self::i64_to_system_time),
                    units: HashMap::new(),
                    sections: Vec::new(),
                };
                jobs.insert(job.id, job);
            }

            let project = Project {
                id: Uuid::parse_str(row.id.as_ref().unwrap()).unwrap().into(),
                name: row.name,
                source_file: PathBuf::from(&row.source_file),
                source_format: row.source_format,
                detected_language: row.detected_language.map(Language::new),
                fidelity_report: row.fidelity_report.as_deref().and_then(|s: &str| {
                    if s == "null" {
                        None
                    } else {
                        serde_json::from_str(s).ok()
                    }
                }),
                export_options: serde_json::from_str(&row.export_options).unwrap(),
                created_at: Self::i64_to_system_time(row.created_at),
                updated_at: Self::i64_to_system_time(row.updated_at),
                metadata: serde_json::from_str(&row.metadata).unwrap(),
                global_glossary: row.global_glossary.as_deref().and_then(|s| serde_json::from_str(s).ok()),
                global_style_guide: row.global_style_guide.as_deref().and_then(|s| serde_json::from_str(s).ok()),
                jobs,
            };
            Ok(Some(project))
        } else {
            Ok(None)
        }
    }

    async fn list_projects(&self) -> Result<Vec<ProjectSummary>, StorageError> {
        let rows = sqlx::query!(
            "SELECT id, name, source_format, detected_language, created_at, updated_at FROM projects ORDER BY updated_at DESC"
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        Ok(rows.into_iter().map(|row| ProjectSummary {
            id: Uuid::parse_str(row.id.as_ref().unwrap()).unwrap().into(),
            name: row.name,
            source_file: "".to_string(),
            source_format: row.source_format,
            created_at: chrono::DateTime::from_timestamp(row.created_at, 0).unwrap().to_rfc3339(),
            updated_at: chrono::DateTime::from_timestamp(row.updated_at, 0).unwrap().to_rfc3339(),
            overall_progress: 0,
        }).collect())
    }

    async fn delete_project(&self, id: &Uuid) -> Result<(), StorageError> {
        let id_str = id.to_string();
        sqlx::query!("DELETE FROM projects WHERE id = ?", id_str)
            .execute(&self.pool)
            .await
            .map_err(|e| StorageError::Sqlx(e.into()))?;
        Ok(())
    }

    async fn save_job(&self, job: &Job, project_id: &Uuid) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await.map_err(|e| StorageError::Sqlx(e.into()))?;

        let config_json = serde_json::to_string(&job.config).unwrap();
        let state_json = serde_json::to_string(&job.state).unwrap();
        let progress_json = serde_json::to_string(&job.progress).unwrap();
        let fidelity_json = serde_json::to_string(&job.fidelity_report).unwrap();
        let export_opts_json = serde_json::to_string(&job.export_options).unwrap();
        let export_report_json = serde_json::to_string(&job.export_report).unwrap();
        let created_at = Self::system_time_to_i64(job.created_at);
        let updated_at = Self::system_time_to_i64(job.updated_at);
        let started_at = job.started_at.map(Self::system_time_to_i64);
        let completed_at = job.completed_at.map(Self::system_time_to_i64);
        let id_str = job.id.to_string();
        let project_id_str = project_id.to_string();

        sqlx::query!(
            r#"
            INSERT INTO jobs (id, project_id, config, state, progress, fidelity_report, export_options, export_report, created_at, updated_at, started_at, completed_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(id) DO UPDATE SET
                config = excluded.config,
                state = excluded.state,
                progress = excluded.progress,
                fidelity_report = excluded.fidelity_report,
                export_options = excluded.export_options,
                export_report = excluded.export_report,
                updated_at = excluded.updated_at,
                started_at = excluded.started_at,
                completed_at = excluded.completed_at
            "#,
            id_str,
            project_id_str,
            config_json,
            state_json,
            progress_json,
            fidelity_json,
            export_opts_json,
            export_report_json,
            created_at,
            updated_at,
            started_at,
            completed_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        tx.commit().await.map_err(|e| StorageError::Sqlx(e.into()))?;
        Ok(())
    }

    async fn load_job(&self, id: &Uuid) -> Result<Option<Job>, StorageError> {
        let id_str = id.to_string();
        let row = sqlx::query!(
            "SELECT id, project_id, config, state, progress, fidelity_report, export_options, export_report, created_at, updated_at, started_at, completed_at FROM jobs WHERE id = ?",
            id_str
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        if let Some(row) = row {
            let job = Job {
                id: Uuid::parse_str(&id_str).unwrap().into(),
                project_id: Uuid::parse_str(&row.project_id).unwrap().into(),
                config: serde_json::from_str(&row.config).unwrap(),
                state: serde_json::from_str(&row.state).unwrap(),
                progress: serde_json::from_str(&row.progress).unwrap(),
                fidelity_report: row.fidelity_report.as_deref().and_then(|s: &str| {
                    if s == "null" {
                        None
                    } else {
                        serde_json::from_str(s).ok()
                    }
                }),
                export_options: row.export_options.as_deref().and_then(|s: &str| {
                    if s == "null" {
                        None
                    } else {
                        serde_json::from_str(s).ok()
                    }
                }),
                export_report: row.export_report.as_deref().and_then(|s: &str| {
                    if s == "null" {
                        None
                    } else {
                        serde_json::from_str(s).ok()
                    }
                }),
                created_at: Self::i64_to_system_time(row.created_at),
                updated_at: Self::i64_to_system_time(row.updated_at),
                started_at: row.started_at.map(Self::i64_to_system_time),
                completed_at: row.completed_at.map(Self::i64_to_system_time),
                units: HashMap::new(),
                sections: Vec::new(),
            };
            Ok(Some(job))
        } else {
            Ok(None)
        }
    }

    async fn load_jobs(&self, project_id: &Uuid) -> Result<Vec<JobSummary>, StorageError> {
        let project_id_str = project_id.to_string();
        let rows = sqlx::query!(
            "SELECT id, config, state, progress, created_at, updated_at FROM jobs WHERE project_id = ? ORDER BY created_at DESC",
            project_id_str
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        Ok(rows.into_iter().map(|row| {
            let config: serde_json::Value = serde_json::from_str(&row.config).unwrap();
            JobSummary {
                id: Uuid::parse_str(row.id.as_ref().unwrap()).unwrap(),
                project_id: *project_id,
                target_language: Language::new(config.get("lang_pair").and_then(|c| c.get("target")).and_then(|t| t.get("0")).and_then(|v| v.as_str()).unwrap_or("pt-BR")),
                state: serde_json::from_str(&row.state).unwrap(),
                progress: serde_json::from_str(&row.progress).unwrap(),
                created_at: chrono::DateTime::from_timestamp(row.created_at, 0).unwrap().to_rfc3339(),
                updated_at: chrono::DateTime::from_timestamp(row.updated_at, 0).unwrap().to_rfc3339(),
            }
        }).collect())
    }

    async fn save_unit(&self, unit: &Unit, job_id: &Uuid) -> Result<(), StorageError> {
        let id_str = unit.id.to_string();
        let source_ref_json = serde_json::to_string(&unit.source_ref).unwrap();
        let kind_json = serde_json::to_string(&unit.kind).unwrap();
        let text_json = serde_json::to_string(&unit.text).unwrap();
        let section_str = unit.section.to_string();
        let state_json = serde_json::to_string(&unit.state).unwrap();
        let translation_json = unit.translation.as_ref().map(|t| serde_json::to_string(t).unwrap());
        let qa_warnings_json = serde_json::to_string(&unit.qa_warnings).unwrap();
        let retry_count = unit.retry_count as i64;
        let metadata_json = serde_json::to_string(&unit.metadata).unwrap();
        let job_id_str = job_id.to_string();

        sqlx::query!(
            r#"
            INSERT INTO units (id, job_id, source_ref, kind, text, section, state, translation, qa_warnings, retry_count, metadata)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(id) DO UPDATE SET
                source_ref = excluded.source_ref,
                kind = excluded.kind,
                text = excluded.text,
                section = excluded.section,
                state = excluded.state,
                translation = excluded.translation,
                qa_warnings = excluded.qa_warnings,
                retry_count = excluded.retry_count,
                metadata = excluded.metadata
            "#,
            id_str,
            job_id_str,
            source_ref_json,
            kind_json,
            text_json,
            section_str,
            state_json,
            translation_json,
            qa_warnings_json,
            retry_count,
            metadata_json,
        )
        .execute(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;
        Ok(())
    }

    async fn load_unit(&self, id: &UnitId) -> Result<Option<Unit>, StorageError> {
        let id_str = id.to_string();
        let row = sqlx::query!(
            "SELECT id, job_id, source_ref, kind, text, section, state, translation, qa_warnings, retry_count, metadata FROM units WHERE id = ?",
            id_str
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        if let Some(row) = row {
            let unit = Unit {
                id: Uuid::parse_str(row.id.as_ref().unwrap()).unwrap().into(),
                job_id: {
                let job_id_str: &str = row.job_id.as_str();
                Uuid::parse_str(job_id_str).unwrap().into()
            },
                source_ref: serde_json::from_str(&row.source_ref).unwrap(),
                kind: serde_json::from_str(&row.kind).unwrap(),
                text: serde_json::from_str(&row.text).unwrap(),
                section: SectionId(Uuid::parse_str(&row.section).unwrap()),
                state: serde_json::from_str(&row.state).unwrap(),
                translation: row.translation.as_deref().map(|t| serde_json::from_str(t).unwrap()),
                qa_warnings: serde_json::from_str(&row.qa_warnings).unwrap(),
                retry_count: row.retry_count as u32,
                metadata: serde_json::from_str(&row.metadata).unwrap(),
            };
            Ok(Some(unit))
        } else {
            Ok(None)
        }
    }

    async fn load_units(&self, job_id: &Uuid, states: &[UnitState]) -> Result<Vec<Unit>, StorageError> {
        let states_json = serde_json::to_string(states).unwrap();
        let job_id_str = job_id.to_string();
        let rows = sqlx::query!(
            "SELECT id, source_ref, kind, text, section, state, translation, qa_warnings, retry_count, metadata FROM units WHERE job_id = ? AND state IN (SELECT value FROM json_each(?))",
            job_id_str,
            states_json
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        Ok(rows.into_iter().map(|row| Unit {
            id: Uuid::parse_str(row.id.as_ref().unwrap()).unwrap().into(),
            job_id: *job_id,
            source_ref: serde_json::from_str(&row.source_ref).unwrap(),
            kind: serde_json::from_str(&row.kind).unwrap(),
            text: serde_json::from_str(&row.text).unwrap(),
            section: SectionId(Uuid::parse_str(&row.section).unwrap()),
            state: serde_json::from_str(&row.state).unwrap(),
            translation: row.translation.as_deref().map(|t| serde_json::from_str(t).unwrap()),
            qa_warnings: serde_json::from_str(&row.qa_warnings).unwrap(),
            retry_count: row.retry_count as u32,
            metadata: serde_json::from_str(&row.metadata).unwrap(),
        }).collect())
    }

    async fn update_unit_state(&self, id: &UnitId, state: UnitState) -> Result<(), StorageError> {
        let state_json = serde_json::to_string(&state).unwrap();
        let id_str = id.to_string();
        sqlx::query!(
            "UPDATE units SET state = ? WHERE id = ?",
            state_json,
            id_str
        )
        .execute(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;
        Ok(())
    }

    async fn update_unit_translation(&self, id: &UnitId, translation: &pgl_domain::MarkedText, warnings: &[pgl_domain::QaWarning]) -> Result<(), StorageError> {
        let translation_json = serde_json::to_string(translation).unwrap();
        let warnings_json = serde_json::to_string(warnings).unwrap();
        let id_str = id.to_string();
        sqlx::query!(
            "UPDATE units SET translation = ?, qa_warnings = ? WHERE id = ?",
            translation_json,
            warnings_json,
            id_str
        )
        .execute(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;
        Ok(())
    }

    async fn save_glossary(&self, glossary: &Glossary) -> Result<(), StorageError> {
        let entries_json = serde_json::to_string(&glossary.entries).unwrap();
        let metadata_json = serde_json::to_string(&glossary.metadata).unwrap();
        let created_at = glossary.metadata.created_at.clone().unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
        let updated_at = glossary.metadata.updated_at.clone().unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
        let id_str = glossary.id.to_string();
        let project_id_str = glossary.project_id.as_ref().map(|u| u.to_string());
        let job_id_str = glossary.job_id.as_ref().map(|u| u.to_string());
        let created_at_str = created_at.clone();
        let updated_at_str = updated_at.clone();
        let lang_source = glossary.lang_pair.source.code();
        let lang_target = glossary.lang_pair.target.code();

        sqlx::query!(
            r#"
            INSERT INTO glossaries (id, project_id, job_id, name, lang_pair_source, lang_pair_target, entries, metadata, created_at, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
            id_str,
            project_id_str,
            job_id_str,
            glossary.name,
            lang_source,
            lang_target,
            entries_json,
            metadata_json,
            created_at_str,
            updated_at_str,
        )
        .execute(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;
        Ok(())
    }

    async fn load_glossary(&self, id: &Uuid) -> Result<Option<Glossary>, StorageError> {
        let id_str = id.to_string();
        let row = sqlx::query!(
            "SELECT id, project_id, job_id, name, lang_pair_source, lang_pair_target, entries, metadata, created_at, updated_at FROM glossaries WHERE id = ?",
            id_str
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        if let Some(row) = row {
            let glossary = Glossary {
                id: Uuid::parse_str(row.id.as_ref().unwrap()).unwrap().into(),
                project_id: row.project_id.as_ref().map(|s| Uuid::parse_str(s).unwrap().into()),
                job_id: row.job_id.as_ref().map(|s| Uuid::parse_str(s).unwrap().into()),
                name: row.name,
                lang_pair: LangPair { source: Language::new(&row.lang_pair_source), target: Language::new(&row.lang_pair_target) },
                entries: serde_json::from_str(&row.entries).unwrap(),
                metadata: serde_json::from_str(&row.metadata).unwrap(),
                created_at: Self::i64_to_system_time(row.created_at),
                updated_at: Self::i64_to_system_time(row.updated_at),
            };
            Ok(Some(glossary))
        } else {
            Ok(None)
        }
    }

    async fn list_glossaries(&self, project_id: &Uuid) -> Result<Vec<Glossary>, StorageError> {
        let project_id_str = project_id.to_string();
        let rows = sqlx::query!(
            "SELECT id, project_id, job_id, name, lang_pair_source, lang_pair_target, entries, metadata, created_at, updated_at FROM glossaries WHERE project_id = ?",
            project_id_str
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        Ok(rows.into_iter().map(|row| Glossary {
            id: Uuid::parse_str(row.id.as_ref().unwrap()).unwrap().into(),
            project_id: row.project_id.as_ref().map(|s| Uuid::parse_str(s).unwrap().into()),
            job_id: row.job_id.as_ref().map(|s| Uuid::parse_str(s).unwrap().into()),
            name: row.name,
            lang_pair: LangPair { source: Language::new(&row.lang_pair_source), target: Language::new(&row.lang_pair_target) },
            entries: serde_json::from_str(&row.entries).unwrap(),
            metadata: serde_json::from_str(&row.metadata).unwrap(),
            created_at: Self::i64_to_system_time(row.created_at),
            updated_at: Self::i64_to_system_time(row.updated_at),
        }).collect())
    }

    async fn save_asset(&self, _asset: &pgl_app::AssetRef) -> Result<(), StorageError> {
        Ok(())
    }

    async fn get_asset(&self, _id: &str) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(None)
    }

    // ========================================================================
    // Translation Memory (TM) methods
    // ========================================================================

    async fn tm_lookup(
        &self,
        source_text: &str,
        source_lang: &Language,
        target_lang: &Language,
        context: Option<&str>,
    ) -> Result<Option<TranslationMemoryEntry>, TranslationMemoryError> {
        let source_lang_str = source_lang.code().to_string();
        let target_lang_str = target_lang.code().to_string();

        let row = if let Some(ctx) = context {
            sqlx::query(
                "SELECT source_text, target_text, source_lang, target_lang, context, quality_score, usage_count, created_at, updated_at FROM translation_memory WHERE source_text = ?1 AND source_lang = ?2 AND target_lang = ?3 AND context = ?4 ORDER BY quality_score DESC, usage_count DESC LIMIT 1",
            )
            .bind(source_text)
            .bind(&source_lang_str)
            .bind(&target_lang_str)
            .bind(ctx)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| TranslationMemoryError::Storage(e.to_string()))?
        } else {
            sqlx::query(
                "SELECT source_text, target_text, source_lang, target_lang, context, quality_score, usage_count, created_at, updated_at FROM translation_memory WHERE source_text = ?1 AND source_lang = ?2 AND target_lang = ?3 AND (context IS NULL OR context = '') ORDER BY quality_score DESC, usage_count DESC LIMIT 1",
            )
            .bind(source_text)
            .bind(&source_lang_str)
            .bind(&target_lang_str)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| TranslationMemoryError::Storage(e.to_string()))?
        };

        Ok(row.map(|r| self.row_to_tm_entry_from_query(&r)))
    }

    /// Batch lookup para evitar N+1 queries
    async fn tm_lookup_batch(
        &self,
        source_texts: &[&str],
        source_lang: &Language,
        target_lang: &Language,
        context: Option<&str>,
    ) -> Result<Vec<Option<TranslationMemoryEntry>>, TranslationMemoryError> {
        if source_texts.is_empty() {
            return Ok(Vec::new());
        }

        let source_lang_str = source_lang.code().to_string();
        let target_lang_str = target_lang.code().to_string();

        // Constrói placeholders para a query IN
        let placeholders: Vec<String> = (0..source_texts.len()).map(|i| format!("?{}", i + 1)).collect();
        let placeholders_str = placeholders.join(", ");

        let query = if let Some(ctx) = context {
            format!(
                "SELECT source_text, target_text, source_lang, target_lang, context, quality_score, usage_count, created_at, updated_at 
                 FROM translation_memory 
                 WHERE source_text IN ({}) AND source_lang = ?{} AND target_lang = ?{} AND context = ?{} 
                 ORDER BY quality_score DESC, usage_count DESC",
                placeholders_str,
                source_texts.len() + 1,
                source_texts.len() + 2,
                source_texts.len() + 3
            )
        } else {
            format!(
                "SELECT source_text, target_text, source_lang, target_lang, context, quality_score, usage_count, created_at, updated_at 
                 FROM translation_memory 
                 WHERE source_text IN ({}) AND source_lang = ?{} AND target_lang = ?{} AND (context IS NULL OR context = '') 
                 ORDER BY quality_score DESC, usage_count DESC",
                placeholders_str,
                source_texts.len() + 1,
                source_texts.len() + 2
            )
        };

        let mut query_builder = sqlx::query(&query);
        
        // Bind source texts
        for text in source_texts {
            query_builder = query_builder.bind(text);
        }
        
        // Bind lang and context
        query_builder = query_builder.bind(&source_lang_str).bind(&target_lang_str);
        if let Some(ctx) = context {
            query_builder = query_builder.bind(ctx);
        }

        let rows = query_builder
            .fetch_all(&self.pool)
            .await
            .map_err(|e| TranslationMemoryError::Storage(e.to_string()))?;

        // Agrupa resultados por source_text (pega o melhor para cada)
        use std::collections::HashMap;
        let mut results_map: HashMap<String, TranslationMemoryEntry> = HashMap::new();
        
        for row in rows {
            let entry = self.row_to_tm_entry_from_query(&row);
            // Só mantém o primeiro (melhor quality_score) para cada source_text
            results_map.entry(entry.source_text.clone()).or_insert(entry);
        }

        // Retorna na mesma ordem dos inputs
        Ok(source_texts.iter()
            .map(|text| results_map.remove(*text))
            .collect())
    }

    async fn tm_store(&self, entry: &TranslationMemoryEntry) -> Result<(), TranslationMemoryError> {
        let source_lang_str = entry.source_lang.code().to_string();
        let target_lang_str = entry.target_lang.code().to_string();
        let context_json = entry.context.as_deref().unwrap_or("");
        let quality_score = entry.quality_score as f64;
        let usage_count = entry.usage_count as i64;
        let created_at = Self::system_time_to_i64(entry.created_at);
        let updated_at = Self::system_time_to_i64(entry.updated_at);

        // Tenta atualizar primeiro; se não existir, insere
        let updated = sqlx::query(
            "UPDATE translation_memory SET target_text = ?1, quality_score = ?2, usage_count = ?3, updated_at = ?4 WHERE source_text = ?5 AND source_lang = ?6 AND target_lang = ?7 AND (context IS NULL OR context = ?8)",
        )
        .bind(&entry.target_text)
        .bind(quality_score)
        .bind(usage_count)
        .bind(updated_at)
        .bind(&entry.source_text)
        .bind(&source_lang_str)
        .bind(&target_lang_str)
        .bind(context_json)
        .execute(&self.pool)
        .await
        .map_err(|e| TranslationMemoryError::Storage(e.to_string()))?;

        if updated.rows_affected() == 0 {
            sqlx::query(
                "INSERT INTO translation_memory (source_text, target_text, source_lang, target_lang, context, quality_score, usage_count, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .bind(&entry.source_text)
            .bind(&entry.target_text)
            .bind(&source_lang_str)
            .bind(&target_lang_str)
            .bind(context_json)
            .bind(quality_score)
            .bind(usage_count)
            .bind(created_at)
            .bind(updated_at)
            .execute(&self.pool)
            .await
            .map_err(|e| TranslationMemoryError::Storage(e.to_string()))?;
        }

        Ok(())
    }

    async fn tm_search(
        &self,
        query: &str,
        source_lang: &Language,
        target_lang: &Language,
        limit: usize,
    ) -> Result<Vec<TranslationMemoryEntry>, TranslationMemoryError> {
        let source_lang_str = source_lang.code().to_string();
        let target_lang_str = target_lang.code().to_string();
        let like_pattern = format!("%{}%", query);

        let rows = sqlx::query(
            "SELECT source_text, target_text, source_lang, target_lang, context, quality_score, usage_count, created_at, updated_at FROM translation_memory WHERE source_text LIKE ?1 AND source_lang = ?2 AND target_lang = ?3 ORDER BY quality_score DESC, usage_count DESC LIMIT ?4",
        )
        .bind(&like_pattern)
        .bind(&source_lang_str)
        .bind(&target_lang_str)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| TranslationMemoryError::Storage(e.to_string()))?;

        Ok(rows.into_iter().map(|r| self.row_to_tm_entry_from_query(&r)).collect())
    }

    async fn tm_import_tmx(
        &self,
        tmx_content: &str,
        source_lang: &Language,
        target_lang: &Language,
    ) -> Result<usize, TranslationMemoryError> {
        let source_lang_str = source_lang.code().to_string();
        let target_lang_str = target_lang.code().to_string();

        let mut reader = Reader::from_str(tmx_content);
        reader.trim_text(true);
        let mut buf = Vec::new();

        let mut current_source: Option<String> = None;
        let mut current_target: Option<String> = None;
        let mut current_lang: Option<String> = None;
        let mut count: usize = 0;

        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(ref e)) => {
                    let name = e.name();
                    let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");
                    if name_str == "tuv" {
                        for attr in e.attributes() {
                            if let Ok(attr) = attr {
                                let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
                                if key == "xml:lang" {
                                    current_lang = Some(std::str::from_utf8(attr.value.as_ref()).unwrap_or("").to_string());
                                }
                            }
                        }
                    }
                }
                Ok(Event::Text(e)) => {
                    let text = e.unescape().unwrap_or_default();
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        match current_lang.as_deref() {
                            Some(lang) if lang == source_lang_str => {
                                current_source = Some(trimmed.to_string());
                            }
                            Some(lang) if lang == target_lang_str => {
                                current_target = Some(trimmed.to_string());
                            }
                            _ => {}
                        }
                    }
                }
                Ok(Event::End(ref e)) => {
                    let name = e.name();
                    let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");
                    if name_str == "tu" {
                        if let (Some(source), Some(target)) = (current_source.take(), current_target.take()) {
                            let entry = TranslationMemoryEntry::new(
                                source,
                                target,
                                source_lang.clone(),
                                target_lang.clone(),
                                None,
                                1.0,
                            );
                            self.tm_store(&entry).await?;
                            count += 1;
                        }
                        current_lang = None;
                    }
                }
                Ok(Event::Eof) => break,
                Err(_) => break,
                _ => {}
            }
            buf.clear();
        }

        Ok(count)
    }

    async fn tm_export_tmx(
        &self,
        source_lang: &Language,
        target_lang: &Language,
    ) -> Result<String, TranslationMemoryError> {
        let source_lang_str = source_lang.code().to_string();
        let target_lang_str = target_lang.code().to_string();

        let rows = sqlx::query(
            "SELECT source_text, target_text, quality_score, usage_count FROM translation_memory WHERE source_lang = ?1 AND target_lang = ?2 ORDER BY quality_score DESC, usage_count DESC",
        )
        .bind(&source_lang_str)
        .bind(&target_lang_str)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| TranslationMemoryError::Storage(e.to_string()))?;

        let mut xml = String::new();
        xml.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
        xml.push_str("\n<tmx version=\"1.4\">");
        xml.push_str(&format!("\n  <header srclang=\"{}\" datatype=\"plaintext\"/>", source_lang_str));
        xml.push_str("\n  <body>");

        for row in rows {
            let source_text: String = row.try_get("source_text").unwrap_or_default();
            let target_text: String = row.try_get("target_text").unwrap_or_default();
            xml.push_str("\n    <tu>");
            xml.push_str(&format!(
                "\n      <tuv xml:lang=\"{}\"><seg>{}</seg></tuv>",
                escape_xml_attr(&source_lang_str),
                escape_xml_text(&source_text)
            ));
            xml.push_str(&format!(
                "\n      <tuv xml:lang=\"{}\"><seg>{}</seg></tuv>",
                escape_xml_attr(&target_lang_str),
                escape_xml_text(&target_text)
            ));
            xml.push_str("\n    </tu>");
        }

        xml.push_str("\n  </body>\n</tmx>");

        Ok(xml)
    }

    fn row_to_tm_entry_from_query(&self, row: &sqlx::sqlite::SqliteRow) -> TranslationMemoryEntry {
        let context: Option<String> = row.try_get("context").ok().flatten();
        TranslationMemoryEntry {
            source_text: row.get("source_text"),
            target_text: row.get("target_text"),
            source_lang: Language::new(row.get::<String, _>("source_lang")),
            target_lang: Language::new(row.get::<String, _>("target_lang")),
            context,
            quality_score: row.get::<f64, _>("quality_score") as f32,
            usage_count: row.get::<i64, _>("usage_count") as u32,
            created_at: Self::i64_to_system_time(row.get("created_at")),
            updated_at: Self::i64_to_system_time(row.get("updated_at")),
        }
    }
}

#[async_trait::async_trait]
impl TranslationMemory for SqliteRepository {
    async fn lookup(
        &self,
        source_text: &str,
        source_lang: &Language,
        target_lang: &Language,
        context: Option<&str>,
    ) -> Result<Option<TranslationMemoryEntry>, TranslationMemoryError> {
        self.tm_lookup(source_text, source_lang, target_lang, context).await
    }

    async fn lookup_batch(
        &self,
        source_texts: &[&str],
        source_lang: &Language,
        target_lang: &Language,
        context: Option<&str>,
    ) -> Result<Vec<Option<TranslationMemoryEntry>>, TranslationMemoryError> {
        self.tm_lookup_batch(source_texts, source_lang, target_lang, context).await
    }

    async fn store(&self, entry: &TranslationMemoryEntry) -> Result<(), TranslationMemoryError> {
        self.tm_store(entry).await
    }

    async fn search(
        &self,
        query: &str,
        source_lang: &Language,
        target_lang: &Language,
        limit: usize,
    ) -> Result<Vec<TranslationMemoryEntry>, TranslationMemoryError> {
        self.tm_search(query, source_lang, target_lang, limit).await
    }

    async fn import_tmx(
        &self,
        tmx_content: &str,
        source_lang: &Language,
        target_lang: &Language,
    ) -> Result<usize, TranslationMemoryError> {
        self.tm_import_tmx(tmx_content, source_lang, target_lang).await
    }

    async fn export_tmx(
        &self,
        source_lang: &Language,
        target_lang: &Language,
    ) -> Result<String, TranslationMemoryError> {
        self.tm_export_tmx(source_lang, target_lang).await
    }
}

/// Escapa texto para uso em conteúdo XML (entre tags)
fn escape_xml_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Escapa texto para uso em atributo XML
fn escape_xml_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[async_trait]
impl ProjectRepository for SqliteRepository {
    async fn save_project(&self, project: &Project) -> Result<(), StorageError> {
        self.save_project(project).await
    }

    async fn load_project(&self, id: &Uuid) -> Result<Option<Project>, StorageError> {
        self.load_project(id).await
    }

    async fn list_projects(&self) -> Result<Vec<ProjectSummary>, StorageError> {
        self.list_projects().await
    }

    async fn delete_project(&self, id: &Uuid) -> Result<(), StorageError> {
        self.delete_project(id).await
    }

    async fn save_job(&self, job: &Job, project_id: &Uuid) -> Result<(), StorageError> {
        self.save_job(job, project_id).await
    }

    async fn load_job(&self, id: &Uuid) -> Result<Option<Job>, StorageError> {
        self.load_job(id).await
    }

    async fn list_jobs(&self, project_id: &Uuid) -> Result<Vec<JobSummary>, StorageError> {
        self.load_jobs(project_id).await
    }

    async fn save_unit(&self, unit: &Unit, job_id: &Uuid) -> Result<(), StorageError> {
        self.save_unit(unit, job_id).await
    }

    async fn load_unit(&self, id: &UnitId) -> Result<Option<Unit>, StorageError> {
        self.load_unit(id).await
    }

    async fn load_units(&self, job_id: &Uuid, states: &[UnitState]) -> Result<Vec<Unit>, StorageError> {
        self.load_units(job_id, states).await
    }

    async fn update_unit_state(&self, id: &UnitId, state: UnitState) -> Result<(), StorageError> {
        self.update_unit_state(id, state).await
    }

    async fn update_unit_translation(&self, id: &UnitId, translation: &pgl_domain::MarkedText, warnings: &[pgl_domain::QaWarning]) -> Result<(), StorageError> {
        self.update_unit_translation(id, translation, warnings).await
    }

    async fn find_project_for_job(&self, job_id: &Uuid) -> Result<Option<Project>, StorageError> {
        let row = sqlx::query(
            "SELECT p.id, p.name, p.source_file, p.source_format, p.detected_language, 
                    p.fidelity_report, p.global_glossary, p.global_style_guide, 
                    p.export_options, p.created_at, p.updated_at, p.metadata
             FROM projects p
             JOIN jobs j ON j.project_id = p.id
             WHERE j.id = ?"
        )
        .bind(job_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| StorageError::Sqlx(e.into()))?;

        if let Some(row) = row {
            let fidelity_report: Option<String> = row.get("fidelity_report");
            let global_glossary: Option<String> = row.get("global_glossary");
            let global_style_guide: Option<String> = row.get("global_style_guide");
            let export_options: Option<String> = row.get("export_options");
            let metadata: Option<String> = row.get("metadata");

            let fidelity_report = fidelity_report.as_deref().and_then(|s| serde_json::from_str(s).ok());
            let global_glossary = global_glossary.as_deref().and_then(|s| serde_json::from_str(s).ok());
            let global_style_guide = global_style_guide.as_deref().and_then(|s| serde_json::from_str(s).ok());
            let export_options: ExportOptions = export_options.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
            let metadata = metadata.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();

            Ok(Some(Project {
                id: Uuid::parse_str(&row.get::<String, _>("id")).map_err(|e| StorageError::Serialization(e.to_string()))?,
                name: row.get("name"),
                source_file: PathBuf::from(row.get::<String, _>("source_file")),
                source_format: row.get("source_format"),
                detected_language: row.get::<Option<String>, _>("detected_language").map(Language),
                fidelity_report,
                jobs: HashMap::new(),
                global_glossary,
                global_style_guide,
                export_options,
                created_at: Self::i64_to_system_time(row.get::<i64, _>("created_at")),
                updated_at: Self::i64_to_system_time(row.get::<i64, _>("updated_at")),
                metadata,
            }))
        } else {
            Ok(None)
        }
    }

}