#Requires -Version 7.0
<#
.SYNOPSIS
Build the Windows desktop application using the versions in Cargo.lock.
.EXAMPLE
pwsh -File .\build.ps1
.EXAMPLE
pwsh -File .\build.ps1 -Configuration Debug -Offline
#>
[CmdletBinding()]
param(
    [ValidateSet('Release', 'Debug')]
    [string] $Configuration = 'Release',

    [switch] $Offline
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

if (-not $IsWindows) {
    throw '此腳本用於 Windows 桌面版本，請在 PowerShell 7／Windows 下執行。'
}

$cargo = Get-Command cargo -CommandType Application -ErrorAction SilentlyContinue
if (-not $cargo) {
    throw '找不到 cargo。請先安裝 Rust MSVC 工具鏈與 Visual Studio C++ Build Tools，並重新開啟 PowerShell 7。'
}

$cargoArguments = @('build', '--locked', '--bin', 'wotr-portrait-manager', '--message-format=json-render-diagnostics')
if ($Configuration -eq 'Release') {
    $cargoArguments += '--release'
}
if ($Offline) {
    $cargoArguments += '--offline'
}

# Resolve the project from the script, so callers can run it from any directory.
Push-Location -LiteralPath $PSScriptRoot
try {
    Write-Host "正在編譯 WotR 肖像工坊（$Configuration）…"
    $executable = $null
    & $cargo.Source @cargoArguments | ForEach-Object {
        $message = $_ | ConvertFrom-Json
        if ($message.reason -eq 'compiler-artifact' -and
            $message.target.name -eq 'wotr-portrait-manager' -and
            $message.executable) {
            $executable = $message.executable
        }
    }
    if ($LASTEXITCODE -ne 0) {
        throw "編譯失敗（cargo 結束碼：$LASTEXITCODE）。請查看上方錯誤訊息。"
    }
    if (-not $executable -or -not (Test-Path -LiteralPath $executable -PathType Leaf)) {
        throw 'Cargo 未回報有效的執行檔，請檢查建置設定。'
    }

    Write-Host "編譯完成：$executable"
}
finally {
    Pop-Location
}
