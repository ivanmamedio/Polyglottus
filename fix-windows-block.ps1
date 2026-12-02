# ============================================================================
# Script de correção para bloqueios do Windows App Control / Defender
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
    "C:\Users\carlo\Documents\Polyglottus\target",
    "C:\Program Files\Rust stable GNU 1.100\bin\rustc.exe",
    "C:\Program Files\Rust stable GNU 1.100\bin\cargo.exe",
    "C:\msys64\mingw64\bin\dlltool.exe"
)

foreach ($path in $paths) {
    try {
        Add-MpPreference -ExclusionPath $path -ErrorAction Stop
        Write-Host "OK: Exclusão adicionada para $path" -ForegroundColor Green
    } catch {
        Write-Warning ("Falha ao adicionar exclusão para " + $path + ": " + $_)
    }
}

Write-Host "`n=== 4. Desabilitando SmartScreen (registro) ===" -ForegroundColor Cyan
try {
    New-Item -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer" -Name "SmartScreen" -Force -ErrorAction Stop | Out-Null
    Set-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SmartScreen" -Name "Enabled" -Value "Off" -Type String -ErrorAction Stop
    Write-Host "OK: SmartScreen desabilitado" -ForegroundColor Green
} catch {
    Write-Warning ("Não foi possível desabilitar SmartScreen: " + $_)
}

Write-Host "`n=== 5. Verificando dlltool.exe ===" -ForegroundColor Cyan
if (Test-Path "C:\msys64\mingw64\bin\dlltool.exe") {
    Write-Host "OK: dlltool encontrado em C:\msys64\mingw64\bin\dlltool.exe" -ForegroundColor Green
} else {
    Write-Warning "dlltool.exe não encontrado em C:\msys64\mingw64\bin\"
}

Write-Host "`n=== Correção concluída ===" -ForegroundColor Cyan
Write-Host "Agora você pode rodar: cargo build --release -p pgl-cli" -ForegroundColor Green
Write-Host "Não esqueça de adicionar o PATH do msys64 antes:" -ForegroundColor Yellow
Write-Host '$env:PATH = "C:\msys64\mingw64\bin;" + $env:PATH' -ForegroundColor Yellow
