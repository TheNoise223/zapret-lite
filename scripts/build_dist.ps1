$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$distDir = Join-Path $root 'dist'
$staticTarget = Join-Path $root 'target\static-dist'
$stageDir = Join-Path $distDir '_stage'
$setupDir = Join-Path $root 'packaging\setup'
$payloadPath = Join-Path $setupDir 'payload.tar.gz'
$outExe = Join-Path $distDir 'zapret-lite-setup.exe'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

Write-Output "=== 1. Build static zapret-lite & zapret-lite-svc (+crt-static) ==="
$env:RUSTFLAGS = '-C target-feature=+crt-static'
Push-Location $root
cargo build --release --offline --target-dir $staticTarget --bins
if ($LASTEXITCODE -ne 0) {
    # Fallback to normal build if an offline index refresh is needed
    cargo build --release --target-dir $staticTarget --bins
    if ($LASTEXITCODE -ne 0) { throw "Main static build failed" }
}
Pop-Location

Write-Output "=== 2. Assemble clean distributable staging tree (no personal lists/settings) ==="
if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path "$stageDir\bin\lists", "$stageDir\configs", "$stageDir\strategies", $distDir | Out-Null

Copy-Item "$staticTarget\release\zapret-lite.exe" "$stageDir\" -Force
Copy-Item "$staticTarget\release\zapret-lite-svc.exe" "$stageDir\" -Force
Copy-Item "$root\app.ico" "$stageDir\" -Force
Copy-Item "$root\app_light.ico" "$stageDir\" -Force
Copy-Item "$root\app_icon.png" "$stageDir\" -Force
Copy-Item "$root\app_icon_light.png" "$stageDir\" -Force
Copy-Item "$root\LICENSE" "$stageDir\" -Force
Copy-Item "$root\THIRD_PARTY_NOTICES.md" "$stageDir\" -Force

$skipBinFiles = @(
    'winws2-split.exe',
    'ip2net.exe',
    'killall.exe',
    'mdig.exe',
    'README.md'
)
Get-ChildItem "$root\bin" -File | Where-Object { $_.Name -notin $skipBinFiles } | ForEach-Object {
    Copy-Item $_.FullName "$stageDir\bin\" -Force
}

$baseLists = @(
    'ipset-all.txt',
    'ipset-exclude.txt',
    'list-exclude.txt',
    'list-general.txt',
    'list-google.txt',
    'youtube-bad-nodes.txt'
)
foreach ($f in $baseLists) {
    $p = "$root\bin\lists\$f"
    if (Test-Path $p) {
        Copy-Item $p "$stageDir\bin\lists\" -Force
    }
}

# Clean default user lists (never ship personal domains or browsing-learned list-auto.txt)
[IO.File]::WriteAllText("$stageDir\bin\lists\list-general-user.txt", "domain.example.abc`n", $utf8NoBom)
[IO.File]::WriteAllText("$stageDir\bin\lists\list-exclude-user.txt", "domain.example.abc`n", $utf8NoBom)
[IO.File]::WriteAllText("$stageDir\bin\lists\ipset-exclude-user.txt", "203.0.113.113/32`n", $utf8NoBom)
[IO.File]::WriteAllText("$stageDir\bin\lists\smarthosts-exclude-user.txt", "# Исключения доменов для SmartHosts (по одному на строку)`n", $utf8NoBom)
$autoHeader = "# zapret-lite: автоматически обнаруженные домены`n# Строки можно добавлять и удалять вручную.`n"
[IO.File]::WriteAllText("$stageDir\bin\lists\list-auto.txt", $autoHeader, $utf8NoBom)

$defaultSettings = @"
{
  "split_tunnel_mode": "domains_only",
  "game_filter_tcp": "1024-65535",
  "game_filter_udp": "1024-65535",
  "strategy_id": "flowseal-alt",
  "auto_start_bypass": true,
  "notifications_enabled": true,
  "watchdog_enabled": true,
  "watchdog_interval_minutes": 15,
  "auto_hostlist_enabled": true,
  "smart_hosts_enabled": true,
  "auto_check_updates": true,
  "ui_mode": "simple"
}
"@
[IO.File]::WriteAllText("$stageDir\configs\settings.json", $defaultSettings.Replace("`r`n", "`n") + "`n", $utf8NoBom)

Copy-Item "$root\strategies\registry.json" "$stageDir\strategies\" -Force

$cargoToml = Get-Content (Join-Path $root 'Cargo.toml') -Raw -Encoding UTF8
$releaseTag = if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') { "v$($Matches[1])-lite" } else { "" }
if ($releaseTag) {
    [IO.File]::WriteAllText("$stageDir\version.txt", "$releaseTag`n", $utf8NoBom)
}

Write-Output "=== 3. Pack payload.tar.gz ==="
if (Test-Path $payloadPath) { Remove-Item $payloadPath -Force }
& "$env:SystemRoot\System32\tar.exe" -czf $payloadPath -C $stageDir .
if ($LASTEXITCODE -ne 0) { throw "tar.exe packing failed" }
Write-Output ("payload.tar.gz: {0:N2} MB" -f ((Get-Item $payloadPath).Length / 1MB))

Write-Output "=== 4. Build static self-extracting zapret-lite-setup.exe ==="
Push-Location $setupDir
cargo build --release --offline
if ($LASTEXITCODE -ne 0) {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "Setup static build failed" }
}
Pop-Location

Copy-Item "$setupDir\target\release\zapret-lite-setup.exe" $outExe -Force
Remove-Item $stageDir -Recurse -Force
Remove-Item $payloadPath -Force

Write-Output "=== 5. Build optional addons & manifest ==="
& (Join-Path $root 'scripts\build_addons.ps1') -ReleaseTag $releaseTag

Write-Output "=== 6. Output ==="
$item = Get-Item $outExe
$hash = (Get-FileHash $outExe -Algorithm SHA256).Hash
Write-Output ("File  : {0}" -f $item.FullName)
Write-Output ("Size  : {0:N2} MB ({1} bytes)" -f ($item.Length / 1MB), $item.Length)
Write-Output ("SHA256: {0}" -f $hash)
