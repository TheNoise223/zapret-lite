param(
    [string]$ReleaseTag
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$distDir = Join-Path $root 'dist'
$catalogPath = Join-Path $root 'packaging\addons\catalog.json'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

if (!(Test-Path $catalogPath)) {
    throw "Missing addon catalog: $catalogPath"
}

$catalog = Get-Content $catalogPath -Raw -Encoding UTF8 | ConvertFrom-Json
if ([string]::IsNullOrWhiteSpace($ReleaseTag)) {
    $cargoToml = Get-Content (Join-Path $root 'Cargo.toml') -Raw -Encoding UTF8
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $ReleaseTag = "v$($Matches[1])-lite"
    } else {
        throw "Could not detect version from Cargo.toml"
    }
}

New-Item -ItemType Directory -Force -Path $distDir | Out-Null

$manifestAddons = @()

foreach ($addon in $catalog.addons) {
    if ($addon.kind -ne 'binary_addon') {
        continue
    }

    $id = [string]$addon.id
    $asset = [string]$addon.asset
    $installMode = [string]$addon.install_mode
    $outArchive = Join-Path $distDir $asset
    $stageDir = Join-Path $distDir "_addon_stage_$id"

    if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

    if ($id -eq 'spotify-rpc') {
        Write-Output "=== Build binary addon: $id (feature: $($addon.cargo_feature)) ==="
        $targetDir = Join-Path $root 'target\static-spotify-rpc'
        $env:RUSTFLAGS = '-C target-feature=+crt-static'
        Push-Location $root
        cargo build --release --offline --target-dir $targetDir --bins --features ([string]$addon.cargo_feature)
        if ($LASTEXITCODE -ne 0) {
            cargo build --release --target-dir $targetDir --bins --features ([string]$addon.cargo_feature)
            if ($LASTEXITCODE -ne 0) { throw "Addon build failed for $id" }
        }
        Pop-Location
        Copy-Item "$targetDir\release\zapret-lite.exe" "$stageDir\" -Force
        Copy-Item "$targetDir\release\zapret-lite-svc.exe" "$stageDir\" -Force
    } else {
        throw "No build rule defined in scripts/build_addons.ps1 for binary_addon '$id'"
    }

    if (Test-Path $outArchive) { Remove-Item $outArchive -Force }
    & "$env:SystemRoot\System32\tar.exe" -czf $outArchive -C $stageDir .
    if ($LASTEXITCODE -ne 0) { throw "tar.exe packing failed for addon $id" }
    Remove-Item $stageDir -Recurse -Force

    $item = Get-Item $outArchive
    $sha = (Get-FileHash $outArchive -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Output ("Addon : {0} -> {1} ({2:N2} MB, sha256={3})" -f $id, $item.Name, ($item.Length / 1MB), $sha)

    $manifestAddons += [ordered]@{
        id           = $id
        install_mode = $installMode
        asset        = $asset
        size_bytes   = [int64]$item.Length
        sha256       = $sha
    }
}

$manifest = [ordered]@{
    schema_version = [int]$catalog.schema_version
    release_tag    = $ReleaseTag
    github_repo    = [string]$catalog.github_repo
    addons         = $manifestAddons
}

$manifestPath = Join-Path $distDir 'zapret-lite-addons-manifest.json'
$json = $manifest | ConvertTo-Json -Depth 6
[IO.File]::WriteAllText($manifestPath, $json.Replace("`r`n", "`n") + "`n", $utf8NoBom)
Write-Output "Manifest: $manifestPath (release_tag=$ReleaseTag)"
