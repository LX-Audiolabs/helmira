# build-local-zip.ps1
# Builds release CLAPs via cargo-aura, packages Helmira-vX.Y.Z-{win|linux}.zip
#
# Default: helmira, both platforms, both AURA 0.16 UI backends.
# wgpu → Helmira.clap; OpenGL → Helmira-gl.clap (distinct clap_id).
# Both sit in the same zip so hosts can load them side by side.
#
# Usage:
#   .\build-local-zip.ps1                              # helmira, win+linux, wgpu+gl
#   .\build-local-zip.ps1 -Platform win                # Windows only
#   .\build-local-zip.ps1 -Platform linux              # Linux cross only
#   .\build-local-zip.ps1 -Vst3                        # Also separate VST3 zips
#
# Linux cross (from Windows) requires:
#   winget install zig.zig --source winget
#   cargo install cargo-zigbuild
#   rustup target add x86_64-unknown-linux-gnu
#   cargo-aura (installed from AURA repo)
# Zig linker is wired via a caller-scoped env var in this script, pointing at
# .cargo/zigcc-*.bat. No .cargo/config.toml linker config - native Linux CI
# stays clean.
#
# Output:
#   dist/Helmira-vX.Y.Z-win.zip     (Helmira.clap + Helmira-gl.clap)
#   dist/Helmira-vX.Y.Z-linux.zip
#   dist/Helmira-vX.Y.Z-{win|linux}-vst3.zip  (with -Vst3)

param(
    [string[]]$Plugins = @("helmira"),
    [Parameter(Position = 1, ValueFromRemainingArguments = $true)]
    [string[]]$ExtraPluginArgs,
    [ValidateSet("win", "linux", "both")]
    [string]$Platform = "both",
    [string]$LinuxTarget = "x86_64-unknown-linux-gnu",
    [switch]$Vst3
)

$ErrorActionPreference = "Stop"
$distDir = "dist"

# CLAP product names (must match aura.toml name → display name)
$clapNames = @{
    "helmira" = "Helmira"
}

# Accept comma-separated single arg: .\build-local-zip.ps1 helmira
if ($Plugins.Count -eq 1 -and $Plugins[0] -match ",") {
    $Plugins = $Plugins[0] -split "," | ForEach-Object { $_.Trim() } | Where-Object { $_ }
}

if ($ExtraPluginArgs) {
    $Plugins = @($Plugins) + @($ExtraPluginArgs | ForEach-Object { ($_ -split ",") } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
}

$Plugins = @($Plugins | ForEach-Object { $_.ToLowerInvariant() })

$platforms = if ($Platform -eq "both") { @("win", "linux") } else { @($Platform) }

function Initialize-LinuxToolchain {
    param([string]$Target)
    if (-not (Get-Command zig -ErrorAction SilentlyContinue)) {
        Write-Warning "zig not on PATH. Install: winget install zig.zig --source winget"
    }
    if (-not (Get-Command cargo-zigbuild -ErrorAction SilentlyContinue)) {
        Write-Warning "cargo-zigbuild not on PATH. Install: cargo install cargo-zigbuild"
    }
    $rustupShow = & rustup target list --installed 2>$null
    if ($rustupShow -notcontains $Target) {
        Write-Host "Adding rustup target $Target ..." -ForegroundColor Yellow
        rustup target add $Target
        if ($LASTEXITCODE -ne 0) { throw "rustup target add failed" }
    }
}

function Get-PluginVersion {
    param([string]$CargoToml)
    $line = Select-String -Path $CargoToml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (-not $line) { throw "No version in $CargoToml" }
    return $line.Matches[0].Groups[1].Value
}

function Get-PluginCargoToml {
    param([string]$Plugin)
    $nested = "plugins/$Plugin/Cargo.toml"
    if (Test-Path $nested) { return $nested }
    if (Test-Path "Cargo.toml") { return "Cargo.toml" }
    return $null
}

function Build-And-Package {
    param(
        [string[]]$PluginList,
        [string]$Plat,
        [string]$Target,
        [hashtable]$Names,
        [string]$OutDir,
        [switch]$IncludeVst3
    )

    $suffix = if ($Plat -eq "linux") { "linux" } else { "win" }
    $bundlesDir = if ($Plat -eq "linux") {
        Join-Path "target\bundles" $Target
    } else {
        "target\bundles"
    }

    $list = $PluginList -join ", "
    Write-Host "=== Building: $list  [$Plat] ===" -ForegroundColor Cyan

    if ($Plat -eq "linux") {
        Initialize-LinuxToolchain -Target $Target
        # Skip fontconfig pkg-config sysroot (Windows host has none).
        # Runtime dlopen of libfontconfig on Linux DAW machines.
        $env:RUST_FONTCONFIG_DLOPEN = "on"
        # Wire the Zig linker here (caller scope) instead of .cargo/config.toml.
        # The .bat rehydrates PATH and invokes `cargo-zigbuild zig cc` so plain
        # `cargo aura build --target` links a glibc .so from a Windows host.
        $linkerVar = "CARGO_TARGET_" + (($Target -replace '-', '_').ToUpperInvariant()) + "_LINKER"
        $linkerBat = Join-Path $PSScriptRoot ".cargo\zigcc-$Target.bat"
        if (-not (Test-Path $linkerBat)) {
            throw "Missing Zig linker wrapper: $linkerBat"
        }
        Set-Item -Path "Env:$linkerVar" -Value $linkerBat
    }

    # cargo-aura builds one plugin + one renderer at a time. Enabling both
    # backends on one target fails at compile time, so wgpu and OpenGL are
    # sequential. Copy each cdylib into target\bundles as <DisplayName>.clap
    # or <DisplayName>-gl.clap.
    $backends = @(
        @{ Label = "wgpu"; ExtraArgs = @(); Suffix = "" },
        @{ Label = "OpenGL"; ExtraArgs = @("--backend", "gl"); Suffix = "-gl" }
    )
    $formats = @("clap")
    if ($IncludeVst3) { $formats += "vst3" }
    foreach ($p in $PluginList) {
        $clapName = $Names[$p]
        $crateName = $p -replace '-', '_'
        # cargo-aura 0.16 maps --release to profile release-plugin (not release).
        $src = if ($Plat -eq "linux") {
            Join-Path "target" $Target | Join-Path -ChildPath "release-plugin" | Join-Path -ChildPath "lib$crateName.so"
        } else {
            Join-Path "target" "release-plugin" | Join-Path -ChildPath "$crateName.dll"
        }
        $dstDir = $bundlesDir
        New-Item -ItemType Directory -Force -Path $dstDir | Out-Null

        foreach ($backend in $backends) {
            $extra = $backend.ExtraArgs -join " "
            $formatArgs = @($formats | ForEach-Object { "--$_" })
            Write-Host "--- cargo aura build $($formatArgs -join ' ') $extra -plug $p [$Plat/$($backend.Label)] ---" -ForegroundColor DarkCyan
            $buildArgs = @("aura", "build") + $formatArgs + $backend.ExtraArgs + @("-plug", $p, "--release")
            if ($Plat -eq "linux") {
                $buildArgs += @("--target", $Target)
            }
            & cargo @buildArgs
            if ($LASTEXITCODE -ne 0) { throw "Build failed ($Plat / $p / $($backend.Label))" }

            $dst = Join-Path $dstDir ($clapName + $backend.Suffix + ".clap")
            if (-not (Test-Path $src)) {
                throw "Built artifact not found: $src"
            }
            Copy-Item -Path $src -Destination $dst -Force
            Write-Host "  -> $dst" -ForegroundColor DarkGray
            if ($IncludeVst3) {
                $name = $clapName + $backend.Suffix
                $arch = if ($Plat -eq "linux") { ($Target -split '-')[0] + "-linux" } else { "x86_64-win" }
                $extension = if ($Plat -eq "linux") { "so" } else { "vst3" }
                $bundleDir = Join-Path $dstDir "$name.vst3/Contents/$arch"
                New-Item -ItemType Directory -Force -Path $bundleDir | Out-Null
                Copy-Item -Path $src -Destination (Join-Path $bundleDir "$name.$extension") -Force
            }
        }
    }

    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    Write-Host "=== Packaging -> $OutDir (bundles: $bundlesDir) ===" -ForegroundColor Cyan

    foreach ($plugin in $PluginList) {
        $cargoToml = Get-PluginCargoToml -Plugin $plugin
        if (-not $cargoToml) {
            Write-Warning "Skipping $plugin - no Cargo.toml"
            continue
        }
        if (-not $Names.ContainsKey($plugin)) {
            Write-Warning "Skipping $plugin - unknown clap name mapping"
            continue
        }

        $ver = Get-PluginVersion -CargoToml $cargoToml
        $clapName = $Names[$plugin]
        $zipBase = ($clapName -replace '[()\s]+', '-').Trim('-')
        foreach ($format in $formats) {
            $bundleFiles = @(
                (Join-Path $bundlesDir ($clapName + ".$format")),
                (Join-Path $bundlesDir ($clapName + "-gl.$format"))
            )
            $formatSuffix = if ($format -eq "vst3") { "-vst3" } else { "" }
            $zipName = "$zipBase-v$ver-$suffix$formatSuffix.zip"
            $zipPath = Join-Path $OutDir $zipName

            $missing = @($bundleFiles | Where-Object { -not (Test-Path $_) })
            if ($missing.Count -gt 0) {
                Write-Error "Bundle not found: $($missing -join ', ')"
                continue
            }

            if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
            Compress-Archive -Path $bundleFiles -DestinationPath $zipPath -Force
            Write-Host "  $zipName" -ForegroundColor Green
        }
    }
}

foreach ($plat in $platforms) {
    Build-And-Package `
        -PluginList $Plugins `
        -Plat $plat `
        -Target $LinuxTarget `
        -Names $clapNames `
        -OutDir $distDir `
        -IncludeVst3:$Vst3
}

# Presets remain separate from the instrument binary and platform packages.
$presetVersion = Get-PluginVersion -CargoToml (Join-Path $PSScriptRoot "Cargo.toml")
$presetZip = Join-Path $distDir "Helmira-Starter-Presets-v$presetVersion.zip"
Compress-Archive -LiteralPath (Join-Path $PSScriptRoot "presets/Starter Pack") -DestinationPath $presetZip -Force
Write-Host "  $presetZip" -ForegroundColor Green

$platLabel = $platforms -join "+"
Write-Host "=== Done: $distDir  [$platLabel] ===" -ForegroundColor Cyan
