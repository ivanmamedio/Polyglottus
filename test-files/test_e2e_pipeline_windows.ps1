# Polyglottus E2E Pipeline Test (Windows PowerShell)
# Testa: import → translate (FakeProvider) → export para cada formato

$CLI_BIN = ".\target\release\pgl-cli.exe"
$TEST_DIR = ".\test-corpus"
$OUTPUT_DIR = ".\test-output"

Write-Host "=== Polyglottus E2E Pipeline Test (Windows) ===" -ForegroundColor Cyan
Write-Host "CLI: $CLI_BIN"
Write-Host ""

if (!(Test-Path $CLI_BIN)) {
    Write-Host "ERRO: CLI não encontrado em $CLI_BIN" -ForegroundColor Red
    Write-Host "Compile primeiro com: cargo build --release -p pgl-cli" -ForegroundColor Yellow
    exit 1
}

New-Item -ItemType Directory -Force -Path $OUTPUT_DIR | Out-Null

$passed = 0
$failed = 0

function Test-Format {
    param($name, $file, $format)

    Write-Host "--- Testando $name ---" -ForegroundColor Yellow

    if (!(Test-Path $file)) {
        Write-Host "  SKIP: arquivo não encontrado: $file" -ForegroundColor Gray
        return
    }

    # 1. Import
    $import_out = & $CLI_BIN import --input $file --name "Teste $name" 2>&1
    $exit = $LASTEXITCODE
    if ($exit -ne 0) {
        Write-Host "  FALHA no import (exit=$exit): $import_out" -ForegroundColor Red
        $script:failed++
        return
    }
    $project_id = ($import_out | Select-String -Pattern '[a-f0-9-]{36}' | Select-Object -First 1).Matches[0].Value
    Write-Host "  Import OK: $project_id" -ForegroundColor Green

    # 2. Translate (FakeProvider)
    $translate_out = & $CLI_BIN translate --project $project_id --provider fake --target-lang pt-BR --batch-size 5 --max-parallel 2 --output-format $format 2>&1
    $exit = $LASTEXITCODE
    if ($exit -ne 0) {
        Write-Host "  FALHA no translate (exit=$exit)" -ForegroundColor Red
        $script:failed++
        return
    }
    Write-Host "  Translate OK" -ForegroundColor Green
    $job_id = ($translate_out | Select-String -Pattern 'Job ID: ([a-f0-9-]{36})' | Select-Object -First 1).Matches[0].Groups[1].Value
    Write-Host "  Job ID: $job_id" -ForegroundColor Gray

    # 3. Export
    $output_file = "$OUTPUT_DIR/test_${name}_translated.$format"
    & $CLI_BIN export --job $job_id --output $output_file --format $format 2>&1 | Out-Null
    $exit = $LASTEXITCODE
    if ($exit -ne 0) {
        Write-Host "  FALHA no export (exit=$exit)" -ForegroundColor Red
        $script:failed++
        return
    }
    Write-Host "  Export OK: $output_file" -ForegroundColor Green

    # 4. Verificar arquivo de saída
    if (Test-Path $output_file) {
        $size = (Get-Item $output_file).Length
        Write-Host "  Saída: $size bytes" -ForegroundColor Green
        $script:passed++
    } else {
        Write-Host "  FALHA: arquivo de saída não gerado" -ForegroundColor Red
        $script:failed++
    }

    Write-Host ""
}

# Testar cada formato
Test-Format -name "TXT"  -file "$TEST_DIR/txt/simple.txt"  -format "txt"
Test-Format -name "MD"   -file "$TEST_DIR/md/simple.md"   -format "md"
Test-Format -name "SRT"  -file "$TEST_DIR/srt/simple.srt" -format "srt"
Test-Format -name "VTT"  -file "$TEST_DIR/vtt/simple.vtt" -format "vtt"
Test-Format -name "HTML" -file "$TEST_DIR/html/simple.html" -format "html"
Test-Format -name "EPUB" -file "$TEST_DIR/epub/simple.epub" -format "epub"

Write-Host "=== Resultado ===" -ForegroundColor Cyan
Write-Host "Passou: $script:passed" -ForegroundColor Green
Write-Host "Falhou: $script:failed" -ForegroundColor Red

if ($script:failed -gt 0) {
    exit 1
}
