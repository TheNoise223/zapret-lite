param(
    [switch]$SkipDistBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$failures = New-Object System.Collections.Generic.List[string]

function Step($name) {
    Write-Host "`n=== $name ===" -ForegroundColor Cyan
}

function Fail($msg) {
    Write-Host "FAIL: $msg" -ForegroundColor Red
    $script:failures.Add($msg)
}

function Pass($msg) {
    Write-Host "OK: $msg" -ForegroundColor Green
}

Push-Location $root
try {
    # 1. Unit & integration tests
    Step "1. Cargo unit & integration tests"
    cargo test --lib
    if ($LASTEXITCODE -ne 0) { Fail "cargo test --lib failed (exit $LASTEXITCODE)" } else { Pass "cargo test --lib passed" }

    # 2. Release build
    Step "2. Cargo release build (+ optional spotify-rpc check)"
    cargo check --features spotify-rpc --bins
    if ($LASTEXITCODE -ne 0) {
        Fail "cargo check --features spotify-rpc --bins failed (exit $LASTEXITCODE)"
    } else {
        Pass "cargo check --features spotify-rpc --bins passed"
    }
    cargo build --release
    if ($LASTEXITCODE -ne 0) {
        Fail "cargo build --release failed (exit $LASTEXITCODE)"
    } else {
        foreach ($exe in @("target\release\zapret-lite.exe", "target\release\zapret-lite-svc.exe")) {
            $p = Join-Path $root $exe
            if (!(Test-Path $p) -or (Get-Item $p).Length -lt 100KB) {
                Fail "Missing or too small release binary: $exe"
            } else {
                Pass "Built $exe ($([math]::Round((Get-Item $p).Length/1KB, 1)) KB)"
            }
        }
    }

    # 3. Core engine binaries
    Step "3. Core engine & driver binaries"
    foreach ($f in @("bin\winws.exe", "bin\winws2.exe", "bin\WinDivert.dll", "bin\WinDivert64.sys", "bin\cygwin1.dll")) {
        $p = Join-Path $root $f
        if (!(Test-Path $p) -or (Get-Item $p).Length -eq 0) {
            Fail "Missing or empty core binary: $f"
        } else {
            Pass "$f present ($([math]::Round((Get-Item $p).Length/1KB, 1)) KB)"
        }
    }

    # 4. Lua scripts integrity
    Step "4. Lua scripts validation"
    $luaFiles = Get-ChildItem (Join-Path $root "bin") -Filter "zapret-*.lua"
    if ($luaFiles.Count -lt 5) {
        Fail "Too few zapret-*.lua files found: $($luaFiles.Count)"
    } else {
        $badLua = 0
        foreach ($lf in $luaFiles) {
            $bytes = [System.IO.File]::ReadAllBytes($lf.FullName)
            if ($bytes.Length -eq 0 -or ($bytes -contains 0)) {
                Fail "Corrupt or empty Lua file: $($lf.Name)"
                $badLua++
            }
        }
        if ($badLua -eq 0) { Pass "$($luaFiles.Count) Lua scripts validated" }
    }

    # 5. Strategy registry JSON
    Step "5. Strategy registry validation"
    $regPath = Join-Path $root "strategies\registry.json"
    if (!(Test-Path $regPath)) {
        Fail "Missing strategies\registry.json"
    } else {
        try {
            $reg = Get-Content $regPath -Raw -Encoding UTF8 | ConvertFrom-Json
            $count = if ($reg.entries) { $reg.entries.Count } elseif ($reg -is [System.Array]) { $reg.Count } else { 0 }
            if ($count -lt 10) {
                Fail "Strategy registry has too few entries: $count"
            } else {
                Pass "strategies\registry.json valid ($count entries)"
            }
        } catch {
            Fail "Invalid JSON in strategies\registry.json: $($_.Exception.Message)"
        }
    }

    # 6. Base system lists
    Step "6. System domain & IP lists"
    foreach ($lst in @("list-general.txt", "list-exclude.txt", "list-google.txt", "ipset-all.txt", "ipset-exclude.txt", "youtube-bad-nodes.txt")) {
        $lp = Join-Path $root "bin\lists\$lst"
        if (!(Test-Path $lp) -or (Get-Item $lp).Length -eq 0) {
            Fail "Missing or empty system list: bin\lists\$lst"
        } else {
            Pass "bin\lists\$lst present ($([math]::Round((Get-Item $lp).Length/1KB, 1)) KB)"
        }
    }

    # 7. Portable installer build & cleanliness check
    if (!$SkipDistBuild) {
        Step "7. Portable setup build & cleanliness check"
        & (Join-Path $root "scripts\build_dist.ps1")
        if ($LASTEXITCODE -ne 0) {
            Fail "scripts\build_dist.ps1 failed (exit $LASTEXITCODE)"
        } else {
            $setupExe = Join-Path $root "dist\zapret-lite-setup.exe"
            if (!(Test-Path $setupExe) -or (Get-Item $setupExe).Length -lt 1MB) {
                Fail "Missing or suspiciously small dist\zapret-lite-setup.exe"
            } else {
                Pass "dist\zapret-lite-setup.exe built ($([math]::Round((Get-Item $setupExe).Length/1MB, 2)) MB)"
            }
            $forbidden = Get-ChildItem (Join-Path $root "dist") -Recurse -File -ErrorAction SilentlyContinue |
                Where-Object { $_.Name -match '-user\.txt$|^list-auto\.txt$|^presets-.*-generated\.txt$|\.bak|^settings\.json$' }
            if ($forbidden) {
                Fail "Forbidden personal files leaked into dist/: $(($forbidden.Name) -join ', ')"
            } else {
                Pass "dist/ is clean (no personal lists or settings.json)"
            }
            $manifestPath = Join-Path $root "dist\zapret-lite-addons-manifest.json"
            if (!(Test-Path $manifestPath)) {
                Fail "Missing dist\zapret-lite-addons-manifest.json"
            } else {
                try {
                    $manifest = Get-Content $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
                    foreach ($a in $manifest.addons) {
                        $ap = Join-Path $root "dist\$($a.asset)"
                        if (!(Test-Path $ap)) {
                            Fail "Missing addon archive: $($a.asset)"
                        } else {
                            $sha = (Get-FileHash $ap -Algorithm SHA256).Hash.ToLowerInvariant()
                            if ($sha -ne ([string]$a.sha256).ToLowerInvariant()) {
                                Fail "SHA-256 mismatch for $($a.asset)"
                            } else {
                                Pass "Addon $($a.id): $($a.asset) SHA-256 OK"
                            }
                        }
                    }
                } catch {
                    Fail "Invalid addons manifest JSON: $($_.Exception.Message)"
                }
            }
        }
    }

    # 8. Live IPC check (if daemon is running)
    Step "8. Live daemon IPC check"
    $svcProc = Get-Process -Name "zapret-lite-svc" -ErrorAction SilentlyContinue
    if ($svcProc) {
        try {
            $pipe = New-Object System.IO.Pipes.NamedPipeClientStream(".", "zapret-lite-svc", [System.IO.Pipes.PipeDirection]::InOut)
            $pipe.Connect(3000)
            $writer = New-Object System.IO.StreamWriter($pipe)
            $writer.AutoFlush = $true
            $reader = New-Object System.IO.StreamReader($pipe)
            $writer.WriteLine('{"cmd":"status"}')
            $resp = $reader.ReadLine()
            $pipe.Dispose()
            if ([string]::IsNullOrWhiteSpace($resp)) {
                Fail "Empty IPC status response from zapret-lite-svc"
            } else {
                $null = $resp | ConvertFrom-Json
                Pass "Live zapret-lite-svc IPC status returned valid JSON"
            }
        } catch {
            Fail "IPC status check failed while zapret-lite-svc is running: $($_.Exception.Message)"
        }
    } else {
        Write-Host "INFO: zapret-lite-svc is not currently running; skipping live IPC probe." -ForegroundColor Yellow
    }

    # 9. Real HTTPS connectivity probes
    Step "9. Real HTTPS connectivity probes"
    foreach ($url in @("https://1.1.1.1", "https://www.youtube.com", "https://discord.com")) {
        $code = curl.exe -s -o NUL -w "%{http_code}" -m 10 $url
        if ($LASTEXITCODE -ne 0 -or $code -eq "000") {
            Fail "HTTPS probe failed for $url (HTTP $code, exit $LASTEXITCODE)"
        } else {
            Pass "HTTPS probe $url -> HTTP $code"
        }
    }
} finally {
    Pop-Location
}

Write-Host "`n==============================="
if ($failures.Count -gt 0) {
    Write-Host "VERIFICATION FAILED ($($failures.Count) issue(s)):" -ForegroundColor Red
    $failures | ForEach-Object { Write-Host " - $_" -ForegroundColor Red }
    exit 1
} else {
    Write-Host "ALL CHECKS PASSED" -ForegroundColor Green
    exit 0
}
