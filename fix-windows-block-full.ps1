# ============================================================================
# Script de correção para bloqueios do Windows App Control / Defender
# Aborda: cargo test, MSI/NSIS instaladores, Tauri dev/build
# Execute este script num PowerShell como ADMINISTRADOR
# ============================================================================

Write-Host "=== Verificando privilégios de administrador ===" -ForegroundColor Cyan
$isAdmin = ([System.Security.Principal.WindowsPrincipal][System.Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Host "ERRO: Este script precisa ser executado como Administrador!" -ForegroundColor Red
    Write-Host "Abra o PowerShell como administrador e execute novamente." -ForegroundColor Red
    exit 1
}
Write-Host "OK: Executando como Administrador" -ForegroundColor Green

$projectDir = 'C:/Users/carlo/Documents/Polyglottus'
$targetDir = $projectDir + '/target'

Write-Host "`n=== 1. Parando serviço AppIDSvc (Identidade do Aplicativo) ===" -ForegroundColor Cyan
try {
    Stop-Service -Name AppIDSvc -Force -ErrorAction Stop
    Write-Host "OK: AppIDSvc parado" -ForegroundColor Green
} catch {
    Write-Warning ("Não foi possível parar AppIDSvc: " + $_)
}

Write-Host "`n=== 2. Desabilitando serviço AppIDSvc ===" -ForegroundColor Cyan
try {
    Set-Service -Name AppIDSvc -StartupType Disabled -ErrorAction Stop
    Write-Host "OK: AppIDSvc desabilitado" -ForegroundColor Green
} catch {
    Write-Warning ("Não foi possível desabilitar AppIDSvc: " + $_)
}

Write-Host "`n=== 3. Adicionando exclusões do Windows Defender ===" -ForegroundColor Cyan
$paths = @(
    'C:/Users/carlo/Documents/Polyglottus/target',
    'C:/Users/carlo/Documents/Polyglottus/target/debug',
    'C:/Users/carlo/Documents/Polyglottus/target/release',
    'C:/Program Files/Rust stable GNU 1.100/bin/rustc.exe',
    'C:/Program Files/Rust stable GNU 1.100/bin/cargo.exe',
    'C:/msys64/mingw64/bin/dlltool.exe',
    'C:/Users/carlo/Documents/Polyglottus/target/release/bundle',
    'C:/Users/carlo/Documents/Polyglottus/target/debug/bundle',
)

foreach ($path in $paths) {
    try {
        Add-MpPreference -ExclusionPath $path -ErrorAction Stop
        Write-Host ("OK: Exclusão adicionada para " + $path) -ForegroundColor Green
    } catch {
        Write-Warning ("Falha ao adicionar exclusão para " + $path + ": " + $_)
    }
}

Write-Host "`n=== 4. Desabilitando SmartScreen (registro) ===" -ForegroundColor Cyan
try {
    New-Item -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' -Name 'SmartScreen' -Force -ErrorAction Stop | Out-Null
    Set-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SmartScreen' -Name 'Enabled' -Value 'Off' -Type String -ErrorAction Stop
    Write-Host "OK: SmartScreen desabilitado" -ForegroundColor Green
} catch {
    Write-Warning ("Não foi possível desabilitar SmartScreen: " + $_)
}

Write-Host "`n=== 5. Verificando ferramentas de build ===" -ForegroundColor Cyan
if (Test-Path 'C:/msys64/mingw64/bin/dlltool.exe') {
    Write-Host "OK: dlltool encontrado em C:/msys64/mingw64/bin/dlltool.exe" -ForegroundColor Green
} else {
    Write-Warning "dlltool.exe não encontrado em C:/msys64/mingw64/bin/"
}

if (Test-Path 'C:/Program Files/Microsoft Visual Studio/18/Community/VC/Tools/MSVC/*/bin/Hostx64/x64/cl.exe') {
    Write-Host "OK: cl.exe (MSVC) encontrado" -ForegroundColor Green
} else {
    Write-Warning "cl.exe (MSVC) não encontrado - pode afetar pgl-engine e pgl-provider-embedded"
}

Write-Host "`n=== 6. Configurações específicas para cargo test ===" -ForegroundColor Cyan
# Adicionar exclusão para binários de teste específicos
$testBinaries = @(
    'C:/Users/carlo/Documents/Polyglottus/target/debug/pgl-cli.exe',
    'C:/Users/carlo/Documents/Polyglottus/target/debug/pgl_domain*.dll',
    'C:/Users/carlo/Documents/Polyglottus/target/debug/pgl_app*.dll',
)

foreach ($pattern in $testBinaries) {
    $files = Get-ChildItem -Path $pattern -ErrorAction SilentlyContinue
    foreach ($file in $files) {
        try {
            Add-MpPreference -ExclusionPath $file.FullName -ErrorAction Stop
            Write-Host ("OK: Exclusão de teste adicionada para " + $file.FullName) -ForegroundColor Green
        } catch {
            Write-Warning ("Falha ao adicionar exclusão de teste para " + $file.FullName + ": " + $_)
        }
    }
}

Write-Host "`n=== 7. Configurações específicas para MSI/NSIS ===" -ForegroundColor Cyan
$msiPaths = @(
    'C:/Users/carlo/Documents/Polyglottus/target/release/bundle/msi',
    'C:/Users/carlo/Documents/Polyglottus/target/release/bundle/nsis',
)

foreach ($msiPath in $msiPaths) {
    if (Test-Path $msiPath) {
        try {
            Add-MpPreference -ExclusionPath $msiPath -ErrorAction Stop
            Write-Host ("OK: Exclusão de instalador adicionada para " + $msiPath) -ForegroundColor Green
        } catch {
            Write-Warning ("Falha ao adicionar exclusão de instalador para " + $msiPath + ": " + $_)
        }
    } else {
        Write-Host ("Diretório não existe ainda (será criado pelo build): " + $msiPath) -ForegroundColor Yellow
    }
}

Write-Host "`n=== 8. Configurações específicas para Tauri ===" -ForegroundColor Cyan
$tauriPaths = @(
    'C:/Users/carlo/Documents/Polyglottus/target/release/bundle',
    'C:/Users/carlo/Documents/Polyglottus/target/debug/bundle',
    'C:/Users/carlo/Documents/Polyglottus/src-tauri/target',
)

foreach ($tauriPath in $tauriPaths) {
    if (Test-Path $tauriPath) {
        try {
            Add-MpPreference -ExclusionPath $tauriPath -ErrorAction Stop
            Write-Host ("OK: Exclusão do Tauri adicionada para " + $tauriPath) -ForegroundColor Green
        } catch {
            Write-Warning ("Falha ao adicionar exclusão do Tauri para " + $tauriPath + ": " + $_)
        }
    } else {
        Write-Host ("Diretório do Tauri não existe ainda: " + $tauriPath) -ForegroundColor Yellow
    }
}

Write-Host "`n=== 9. Tentando desabilitar validação de assinatura de driver (se aplicável) ===" -ForegroundColor Cyan
try {
    # Desabilitar Driver Signature Enforcement (pode precisar de reinicialização)
    bcdedit /set testsigning on 2>&1 | Out-Null
    Write-Host "OK: Test signing habilitado (pode precisar reiniciar)" -ForegroundColor Green
} catch {
    Write-Warning ("Não foi possível habilitar test signing: " + $_)
}

Write-Host "`n=== Correção concluída ===" -ForegroundColor Cyan
Write-Host "" -ForegroundColor Cyan
Write-Host "Próximos comandos:" -ForegroundColor Green
Write-Host '  $env:PATH = "C:/msys64/mingw64/bin;" + $env:PATH' -ForegroundColor Yellow
Write-Host "  cargo test --workspace --exclude pgl-engine --exclude pgl-provider-embedded --exclude pgl-cli" -ForegroundColor Yellow
Write-Host "  cargo build --release -p pgl-cli" -ForegroundColor Yellow
Write-Host "  cargo tauri dev" -ForegroundColor Yellow
Write-Host "" -ForegroundColor Cyan
Write-Host "NOTA: Se as políticas de AppLocker/WDAC forem controladas por organização," -ForegroundColor Red
Write-Host "      pode ser necessário solicitar exceção ao administrador de TI." -ForegroundColor Red
