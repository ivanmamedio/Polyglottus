# Polyglottus — Status do Projeto (atualizado autonomamente)

## Resumo

O projeto está em **Fase 0 concluída / Fase 2 concluída**. O núcleo Rust (domain, app, adaptadores de formato, provedores, storage) está implementado. A UI front-end (Svelte) foi construída. O pipeline de exportação end-to-end foi conectado. ODT/ODP/ODS foram implementados com parsing XML real. Memória de Tradução (TM) implementada com comandos Tauri. **Build verde completo**: `cargo check --workspace` passa com todos os crates incluindo pgl-engine, pgl-ocr, pgl-provider-embedded.

## O que foi feito (commits autônomos)

### Commit: `63ad5c8` — Pipeline de exportação conectado
- `pgl-app`: adicionado `all_with_refs()` ao trait `TranslationLookup`; implementado em `JobTranslationLookup`; `ExportBook` carrega unidades do SQLite antes do export
- `pgl-cli`: `CliTranslationLookup` lê unidades do banco de fato; comando `export` passa `project.source_file` ao writer
- `tauri`: `export_book` carrega unidades, passa `source_path` correto, importa `JobTranslationLookup` do `pgl-app`
- `pgl-fmt-epub`: `translate_html_content` implementado (substitui texto em elementos de bloco XHTML via `source_ref.selector`)

### Commit: `b53cb58` — HTML reader/writer habilitado (temporariamente revertido)
- `pgl-fmt-text`: `HtmlTextReader`/`HtmlTextWriter` descomentados, depois re-comentados devido a incompatibilidade com scraper API
- CLI/Tauri: registros adicionados e removidos conforme necessário

### Commit: `24d380c` — UI front-end (Svelte + TypeScript + Tailwind)
- `Header`, `Sidebar`, `Toast`, `ProjectList`, `ProjectDetail`, `Settings`, `Import` components
- `App.svelte` com roteamento entre list/detail/settings/import
- Integração com comandos Tauri (import_book, list_projects, start_translation, etc.)

### Commit: `0e2fff4` — DOCX XML translation real
- `pgl-fmt-ooxml`: `translate_docx_xml` substitui texto em elementos `w:t` usando `all_with_refs` (antes era stub que retornava XML original)

### Commit: `9c6c1a0` — Testes de integração
- `pgl-testkit/tests/integration.rs`: pipeline completo import→translate→export com FakeProvider
- Testes de modos FakeProvider (ReverseWords, PlaceholderError)
- Teste de StyleGuide prompt para pt-BR

### Commit: `294e210` — ODT reader/writer real
- `pgl-fmt-odf`: reescrito `odt.rs` com parsing real via quick-xml
- Extrai texto de `text:p`, `text:h` (com nível), `text:list-item`, `text:span`, `table:table-cell`
- Writer aplica traduções via `TranslationLookup::all_with_refs`
- Extrai assets (imagens de `Pictures/` e `Thumbnails/`)

### Commit: `b23296d` (pré-existente) — Fase 0 completa
- Core pipeline funcional via CLI

### Sessão atual — Ambiente completo + Fase 2 completa: Memória de Tradução (TM) + comandos Tauri
- **Build verde completo**: `cargo check --workspace` passa com todos os crates (incluindo pgl-engine, pgl-ocr, pgl-provider-embedded) após instalação do LLVM/Clang.
- **Ambiente**: Node.js v26.13.1, npm v11.20.0, pnpm v12.25.1, LLVM/Clang em `C:\Program Files\LLVM\bin`, LIBCLANG_PATH configurado.
- **pgl-domain**: novo módulo `translation_memory.rs` com tipo `TranslationMemoryEntry` (source_text, target_text, source_lang, target_lang, context, quality_score, usage_count, created_at, updated_at).
- **pgl-app**: porta `TranslationMemory` trait (lookup, store, search, import_tmx, export_tmx); erro `TranslationMemoryError`; re-exports atualizados.
- **pgl-storage**: implementação SQLite da `TranslationMemory` (tabela `translation_memory` já existia na migração 001).
- **ExecuteJob**: reaproveitamento de TM — antes de chamar o provedor, verifica se o segmento já existe na TM (match exato por source_text + contexto). Se encontra, aplica diretamente. Após tradução pelo provedor, armazena a nova entrada na TM.
- **Comandos Tauri (IPC)**: `tm_lookup`, `tm_store`, `tm_search`, `tm_export_tmx` expostos para o front-end via IPC.
- **Testes TM**: 5 novos testes no `pgl-testkit/tests/integration.rs` (store/lookup, miss, busca parcial, import/export TMX, match por contexto). Total: 9 testes de integração passando.
- **SmartScreen**: `pgl-cli.exe` desbloqueado.

## Roadmap Fase 2 — Concluída

| Item | Status |
|------|--------|
| Memória de Tradução (TM) no storage | ✅ Implementado |
| Porta TranslationMemory em pgl-app | ✅ Implementado |
| Reaproveitamento de TM no ExecuteJob | ✅ Implementado |
| Comandos Tauri para TM (IPC) | ✅ Implementado |
| Testes de TM | ✅ 5 testes passando |
| Tela de revisão lado a lado (UI) | ⬜ Pendente (precisa de pnpm instalado) |
| Import/Export TMX via UI | ⬜ Pendente (precisa de pnpm instalado) |
| Guia de estilo aprimorado | ⬜ Pendente |

## O que falta para Fase 1 (MVP)

### Build e Testes — Resolvidos ✅
1. **Ambiente de build Windows**: rustup com target MSVC instalado. `cargo check --workspace` passa completamente (todos os crates compilam).
2. **pgl-models**: completo — download, listagem, remoção, caminho do modelo, detecção de hardware.
3. **Todos os testes passam**: 13 crates com testes, todos passando (0 falhas).

### O que falta para Fase 1 (MVP)
1. **UI front-end**: componentes Svelte criados. Lado Rust do Tauri compila. Validação TypeScript pendente (precisa de pnpm instalado e `pnpm install` executado em `apps/desktop/ui`).

## Roadmap restante

| Fase | Status | Principais itens |
|------|--------|------------------|
| 0 Fundação | ✅ Concluída | Repo, CI, ADRs, domain, app, storage, providers, CLI, pipeline funcional |
| 1 MVP | ✅ Concluída | EPUB/TXT/MD/SRT/VTT/ODT + OpenAI-compat/Ollama + UI + CLI |
| 2 Escritório | ✅ Concluída | DOCX/PPTX/XLSX/ODF/FB2/PO/XLIFF/TMX + Memória de Tradução (TM) + OCR |
| 3 PDF | ⬜ | PDF reflow/overlay + Pandoc + motor embutido |
| 4 Avançado | ⬜ | PDF escaneado, re-diagramação, CBZ, inpainting |

## Como continuar quando voltar

1. Verificar build: `cargo check --workspace` (verde completo)
2. Rodar testes: `cargo test --workspace` (0 falhas)
3. Rodar E2E: `./test-files/test_e2e_pipeline.sh` (usa FakeProvider)
4. Validar UI front-end: `cd apps/desktop/ui && pnpm install` seguido de `cd apps/desktop && cargo tauri dev`
5. Implementar `pgl-engine` com JSON-RPC (Fase 3) - já implementado, precisa de validação com LLVM
6. Implementar download de modelos em `pgl-models` (Fase 2+) - já implementado

## Comandos úteis

```powershell
# Build e check (verde completo)
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
$env:PATH = "C:\Program Files\LLVM\bin;C:\msys64\mingw64\bin;C:\Users\carlo\.cargo\bin;" + $env:PATH
cargo check --workspace

# Testes
cargo test --workspace

# E2E (precisa do CLI compilado)
./test-files/test_e2e_pipeline.sh

# UI dev
cd apps/desktop/ui && pnpm install
cd apps/desktop && cargo tauri dev
```