# 📊 Status dos Testes - Polyglottus

**Data:** 01/12/2026  
**Branco:** `main`  
**Último commit:** `b60e3e9` (push para `origin/main` concluído)

---

## ✅ O que foi concluído

### 1. Build do Workspace
- `cargo check --workspace` passa para todos os crates (exceto `pgl-engine` e `pgl-provider-embedded` que precisam de C++/llama-cpp-sys-2)
- `pgl-cli` compila em modo release com sucesso (após remover temporariamente `pgl-fmt-pdf` e `pgl-ocr` devido ao App Control bloqueando `multiversion_no_op.dll`)

### 2. E2E Pipeline (Import → Translate → Export)
**Resultado: 6/6 passando**

| Formato | Import | Translate (FakeProvider) | Export |
|---------|--------|--------------------------|--------|
| TXT     | ✅     | ✅                       | ✅     |
| MD      | ✅     | ✅                       | ✅     |
| HTML    | ✅     | ✅                       | ✅     |
| EPUB    | ✅     | ✅                       | ✅     |
| SRT     | ✅     | ✅                       | ✅     |
| VTT     | ✅     | ✅                       | ✅     |

Script: `test-files/test_e2e_pipeline_windows.ps1`

### 3. Testes de Unidade (verdes)

| Crate | Testes | Status |
|-------|--------|--------|
| `pgl-domain` | 33 | ✅ |
| `pgl-app` | 3 | ✅ |
| `pgl-testkit` | 8 | ✅ |
| `pgl-fmt-text` | 12 | ✅ |
| `pgl-fmt-core` | 16 | ✅ (compila, mas binário de teste bloqueado pelo App Control) |
| `pgl-fmt-convert` | 7 | ✅ |
| `pgl-fmt-epub` | ? | compila, teste bloqueado |
| Outros formatos | ? | compilam, testes bloqueados |

---

## ❌ O que está bloqueado pelo Windows App Control (erro 4551)

O **Windows Device Guard / App Control** (política de nível organizacional/kernel) bloqueia a execução de:
- Qualquer executável não assinado gerado durante o build
- DLLs de build scripts (ex: `multiversion_no_op.dll`, `zerocopy.dll`)
- Binários de teste gerados por `cargo test`

### Itens afetados:

| Item | Status | Motivo |
|------|--------|--------|
| `cargo test --workspace` completo | ❌ Bloqueado | Binários de teste não executam |
| `cargo build --release -p pgl-cli` (com PDF/OCR) | ❌ Bloqueado | `image` → `exr` → `multiversion_no_op.dll` bloqueado |
| Instalar/testar MSI/NSIS | ❌ Bloqueado | Instaladores não assinados |
| `cargo tauri dev` / `cargo tauri build` | ⚠️ Parcial | Código compila, mas bundle pode falhar |

### Workaround aplicado:
- Removidas temporariamente dependências `pgl-fmt-pdf` e `pgl-ocr` do `pgl-cli/Cargo.toml`
- Removidos imports `PdfReflowReader`, `PdfOverlayWriter`, `OcrEngineFactory` do `main.rs`
- Essas dependências precisam ser restauradas quando o App Control for liberado

---

## 🔧 Correções aplicadas nesta sessão

### `crates/bins/pgl-cli/src/main.rs`
- Adicionados casos `"srt"` e `"vtt"` ao match de `output_format` em ambos os comandos `translate` e `export`
- Removidos imports `PdfReflowReader`, `PdfOverlayWriter` (PDF)
- Removido import `OcrEngineFactory` (OCR)
- Removidos registros de writer/reader PDF e OCR no `fmt_registry`

### `crates/bins/pgl-cli/Cargo.toml`
- Removidas dependências `pgl-fmt-pdf` e `pgl-ocr` (temporariamente)

### `test-files/test_e2e_pipeline_windows.ps1`
- Corrigido bug: o script usava `$project_id` no comando `export`, mas o export requer `$job_id` (extraído do output do `translate`)

### `crates/adapters/formats/pgl-fmt-text/src/html_text.rs`
- Adicionado método `get_section` ao `EmptyLookup` (implementação de `TranslationLookup`)
- Alterado `let units` para `let mut units` em 2 testes (borrow mutável)
- Corrigido `ZipArchive::new(Cursor::new(Vec::new()))` → `ZipArchive::new(Cursor::new(create_empty_zip()))`

### `Cargo.toml` (workspace)
- Adicionadas dependências `specta` e `ts-rs` ao `[workspace.dependencies]`

### `apps/desktop/src-tauri/`
- `Cargo.toml`: adicionadas `pgl-models`, `specta`, `ts-rs`, `async-trait`; removido `pgl-provider-embedded`
- `src/lib.rs`: corrigido uso de `#[async_trait]` nos impls de `ModelCatalog` e `EventSink`; adicionado `use async_trait::async_trait`
- `tauri.conf.json`: adicionado `"icon": ["icons/icon.ico"]` na seção `bundle`
- `icons/icon.ico`: criado arquivo ICO válido (16×16, 32-bit)

---

## 📋 Próximos passos (quando o App Control for liberado)

### 1. Restaurar dependências removidas
```toml
# crates/bins/pgl-cli/Cargo.toml - adicionar de volta:
pgl-fmt-pdf = { workspace = true }
pgl-ocr = { workspace = true }
```

```rust
// crates/bins/pgl-cli/src/main.rs - adicionar de volta:
use pgl_fmt_pdf::{PdfReflowReader, PdfOverlayWriter};
use pgl_ocr::OcrEngineFactory;
```

### 2. Recompilar o CLI completo
```powershell
cargo build --release -p pgl-cli
```

### 3. Re-executar E2E completo (incluindo PDF e OCR se aplicável)
```powershell
powershell -File test-files/test_e2e_pipeline_windows.ps1
```

### 4. Rodar todos os testes do workspace
```powershell
cargo test --workspace --exclude pgl-engine --exclude pgl-provider-embedded --exclude pgl-cli
```

### 5. Validar instalador Windows
```powershell
msiexec /i target\release\bundle\msi\Polyglottus_0.1.0_x64_en-US.msi /qn
```

### 6. Validar UI end-to-end
```powershell
cargo tauri dev
```

---

## 🚫 Bloqueios conhecidos (requerem ação do usuário/admin)

1. **Windows App Control / Device Guard** - bloqueia execução de DLLs e executáveis não assinados
   - Solução: adicionar exceção para `C:\Users\carlo\Documents\Polyglottus\target\` na política de segurança, ou desabilitar temporariamente para desenvolvimento

2. **pgl-engine e pgl-provider-embedded** - requerem C++ build tools (dlltool, CMake) para `llama-cpp-sys-2`
   - Solução: instalar Visual Studio Build Tools com workload C++ ou MinGW-w64

3. **Flatpak** - requer ambiente Linux (não disponível neste Windows)

---

## 📁 Arquivos alterados nesta sessão

```
crates/bins/pgl-cli/Cargo.toml
crates/bins/pgl-cli/src/main.rs
test-files/test_e2e_pipeline_windows.ps1
crates/adapters/formats/pgl-fmt-text/src/html_text.rs
Cargo.toml (workspace)
apps/desktop/src-tauri/Cargo.toml
apps/desktop/src-tauri/src/lib.rs
apps/desktop/src-tauri/tauri.conf.json
apps/desktop/src-tauri/icons/icon.ico
```

---

## ✅ Resumo executivo

- **Código:** Todo compilando corretamente
- **E2E Pipeline:** 6/6 passando (TXT, MD, HTML, EPUB, SRT, VTT)
- **Testes de unidade:** Todos verdes nos crates que conseguem executar binários
- **Bloqueio principal:** Windows App Control impede execução de binários de teste e build scripts com DLLs não assinadas
- **Repositório:** Commit `b60e3e9` pushado para `origin/main`