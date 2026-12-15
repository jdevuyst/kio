#Requires -Version 7.0
# Build the launcher before asking it to install any development tools.
[CmdletBinding()]
param([switch] $Help)
if ($Help) {
    "Usage: pwsh -File ci/bootstrap.ps1"
    "Build kio-ci with the pinned Rust toolchain and print its path."
    "Choose development tools in a terminal. Scripts only print next steps."
    "KIO_TOOLCHAINS_ROOT overrides the shared tool store with an absolute directory."
    return
}
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-BootstrapTool([string] $Program, [string[]] $Arguments) {
    & $Program @Arguments | ForEach-Object { [Console]::Error.WriteLine($_) }
    if ($LASTEXITCODE -ne 0) { throw "$Program exited with $LASTEXITCODE" }
}

function Restore-BootstrapVariable([string] $Name, $Value) {
    if ($null -eq $Value) {
        Remove-Item -LiteralPath "Env:$Name" -ErrorAction SilentlyContinue
    } else {
        [Environment]::SetEnvironmentVariable($Name, $Value)
    }
}

function Get-ToolStore {
    $store = $env:KIO_TOOLCHAINS_ROOT
    if (!$store) {
        $primary = $PWD.Path
        if (Test-Path -LiteralPath .git) {
            $trees = @(git -c core.quotePath=false worktree list --porcelain)
            if ($LASTEXITCODE -ne 0 -or !$trees -or $trees[0] -notmatch '^worktree (.+)$') {
                throw 'Cannot list worktrees. Set KIO_TOOLCHAINS_ROOT.'
            }
            $primary = $Matches[1]
            if (!(Test-Path -LiteralPath (Join-Path $primary '.git'))) {
                throw 'Primary checkout unavailable. Set KIO_TOOLCHAINS_ROOT.'
            }
        }
        $store = Join-Path $primary '.toolchains'
    }
    if (![IO.Path]::IsPathFullyQualified($store) -or $store -match '(^|[\\/])\.\.([\\/]|$)') {
        throw 'KIO_TOOLCHAINS_ROOT must be absolute without ..'
    }
    $store = [IO.Path]::GetFullPath($store)
    if (![IO.Directory]::GetParent($store)) { throw 'A filesystem root cannot be a toolchain store' }
    return $store
}

function Assert-Rustup([string] $Path, [string] $Expected) {
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Expected) {
        throw "Rustup checksum mismatch for $Path"
    }
}

function Install-BootstrapRust([string] $Store, [string] $Rust, [string] $Triple, [string] $Suffix,
                               [string] $Version, [string] $Checksum) {
    $manager = Join-Path $Store 'cargo-manager'
    $rustup = Join-Path $manager "bin/rustup$Suffix"
    $bin = Join-Path $env:RUSTUP_HOME "toolchains/$Rust-$Triple/bin"
    $lock = Join-Path $Store 'setup.lock'
    $init = Join-Path $lock "rustup-init$Suffix"
    $oldHome = $env:CARGO_HOME
    [IO.Directory]::CreateDirectory($Store) | Out-Null
    # A competing setup owns its own lock. Enter cleanup only after acquisition.
    New-Item -ItemType Directory -Path $lock | Out-Null
    try {
        [IO.File]::WriteAllText((Join-Path $lock 'pid'), "$PID")
        foreach ($dir in @($manager, (Join-Path $manager 'bin'), $env:RUSTUP_HOME)) {
            if ((Test-Path -LiteralPath $dir) -and ((Get-Item -Force -LiteralPath $dir).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw "Refusing linked tool directory $dir"
            }
        }
        $env:CARGO_HOME = $manager
        if (!(Test-Path -LiteralPath $rustup -PathType Leaf)) {
            $url = "https://static.rust-lang.org/rustup/archive/$Version/$Triple/rustup-init$Suffix"
            Invoke-WebRequest -Uri $url -OutFile $init
            Assert-Rustup $init $Checksum
            if (!$IsWindows) { Invoke-BootstrapTool chmod @('+x', $init) }
            Invoke-BootstrapTool $init @('-y', '--no-modify-path', '--default-toolchain', 'none', '--profile', 'minimal')
        }
        Assert-Rustup $rustup $Checksum
        if (!(Test-Path -LiteralPath "$bin/rustc$Suffix") -or !(Test-Path -LiteralPath "$bin/cargo$Suffix")) {
            Invoke-BootstrapTool $rustup @('toolchain', 'install', $Rust, '--profile', 'minimal', '--no-self-update')
        }
    } finally {
        Restore-BootstrapVariable CARGO_HOME $oldHome
        [IO.File]::Delete($init)
        [IO.File]::Delete((Join-Path $lock 'pid'))
        [IO.Directory]::Delete($lock)
    }
    return $bin
}

$original = @{}
foreach ($key in 'KIO_TOOLCHAINS_ROOT','RUSTUP_HOME','RUSTC','RUSTDOC','PATH') {
    $original[$key] = [Environment]::GetEnvironmentVariable($key)
}
Push-Location -LiteralPath (Split-Path $PSScriptRoot -Parent)
try {
    $os = if ($IsWindows) { 'windows' } elseif ($IsMacOS) { 'macos' } else { 'linux' }
    $suffix = if ($IsWindows) { '.exe' } else { '' }
    $arch = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
    $pins = Get-Content -LiteralPath 'tools/toolchains/rustup.toml' -Raw
    $config = Get-Content -LiteralPath '.mise/config.toml' -Raw
    if ($config -notmatch '(?m)^rust = \{ version = "([0-9.]+)"') { throw 'Missing Rust pin' }
    $rust = $Matches[1]
    if ($pins -notmatch '^version = "([0-9.]+)"') { throw 'Missing Rustup pin' }
    $version = $Matches[1]
    $section = "(?m)^\[platform\.$os-$arch\]\s+" + 'triple = "([\w-]+)"\s+sha256 = "([a-f0-9]{64})"'
    if ($pins -notmatch $section) { throw "Missing Rustup pins for $os-$arch" }
    $triple, $checksum = $Matches[1], $Matches[2]
    $env:KIO_TOOLCHAINS_ROOT = Get-ToolStore
    $env:RUSTUP_HOME = Join-Path $env:KIO_TOOLCHAINS_ROOT 'rustup'
    $bin = Install-BootstrapRust $env:KIO_TOOLCHAINS_ROOT $rust $triple $suffix $version $checksum
    $env:PATH = $bin + [IO.Path]::PathSeparator + $env:PATH
    $env:RUSTC = Join-Path $bin "rustc$suffix"
    $env:RUSTDOC = Join-Path $bin "rustdoc$suffix"
    $reported = & $env:RUSTC --version
    if ($LASTEXITCODE -ne 0 -or $reported -notlike "rustc $rust *") { throw "Expected Rust $rust in $bin" }
    $target = Join-Path $PWD.Path 'ci/target'
    Invoke-BootstrapTool "$bin/cargo$suffix" @('build', '--locked', '--manifest-path', 'ci/Cargo.toml', '--bin', 'kio-ci', '--target-dir', $target)
    $binary = Join-Path $target "debug/kio-ci$suffix"
    if (!(Test-Path -LiteralPath $binary -PathType Leaf)) { throw "Missing executable after build $binary" }
    & $binary toolchain setup
    if ($LASTEXITCODE -ne 0) { throw "Toolchain setup exited with $LASTEXITCODE" }
    $binary
} finally {
    foreach ($key in $original.Keys) { Restore-BootstrapVariable $key $original[$key] }
    Pop-Location
}
