#requires -Version 5.1
# Prism-IR verification harness. Exits 0 only when every check passes.
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

$cargoDir = Join-Path $env:USERPROFILE '.cargo\bin'
if (Test-Path -LiteralPath $cargoDir) { $env:Path = "$cargoDir;$env:Path" }

$script:Failed = $false
$script:Results = New-Object System.Collections.Generic.List[string]

function Write-Pass([string]$Name, [string]$Detail) {
    $script:Results.Add("[PASS] $Name - $Detail")
}
function Write-Fail([string]$Name, [string]$Detail) {
    $script:Failed = $true
    $script:Results.Add("[FAIL] $Name - $Detail")
}
function Invoke-Native([string]$Exe, [string[]]$CmdArgs) {
    $old = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $out = & $Exe @CmdArgs 2>&1 | Out-String
    $code = $LASTEXITCODE
    $ErrorActionPreference = $old
    return @{ Code = $code; Output = $out.Trim() }
}
function Test-NonEmptyString($Value) {
    return ($Value -is [string]) -and ($Value.Trim().Length -gt 0)
}
function Test-PositiveInt($Value) {
    if ($Value -is [int] -or $Value -is [long]) { return ($Value -ge 1) }
    return $false
}

$cargo = 'cargo'
$rustc = 'rustc'
$prismExe = Join-Path $root 'target\debug\prism.exe'

# 1. Toolchain
try {
    $cv = Invoke-Native $cargo @('--version')
    $rv = Invoke-Native $rustc @('--version')
    $fv = Invoke-Native $cargo @('fmt', '--version')
    $clv = Invoke-Native $cargo @('clippy', '--version')
    if ($cv.Code -eq 0 -and $rv.Code -eq 0 -and $fv.Code -eq 0 -and $clv.Code -eq 0) {
        Write-Pass 'toolchain' "$($cv.Output); $($rv.Output)"
    } else {
        Write-Fail 'toolchain' "cargo/rustc/rustfmt/clippy not available"
    }
} catch {
    Write-Fail 'toolchain' $_.Exception.Message
}

# 2. cargo fmt --check
try {
    $r = Invoke-Native $cargo @('fmt', '--all', '--', '--check')
    if ($r.Code -eq 0) { Write-Pass 'cargo fmt' 'clean' } else { Write-Fail 'cargo fmt' $r.Output }
} catch { Write-Fail 'cargo fmt' $_.Exception.Message }

# 3. cargo clippy -D warnings
try {
    $r = Invoke-Native $cargo @('clippy', '--all-targets', '--', '-D', 'warnings')
    if ($r.Code -eq 0) { Write-Pass 'cargo clippy' 'zero warnings' } else { Write-Fail 'cargo clippy' $r.Output }
} catch { Write-Fail 'cargo clippy' $_.Exception.Message }

# 4. cargo test --all-targets and test count >= 24
try {
    $r = Invoke-Native $cargo @('test', '--all-targets')
    if ($r.Code -ne 0) {
        Write-Fail 'cargo test' $r.Output
    } else {
        $passed = 0
        foreach ($m in [regex]::Matches($r.Output, 'test result: ok\. (\d+) passed')) {
            $passed += [int]$m.Groups[1].Value
        }
        if ($passed -ge 24) { Write-Pass 'cargo test' "$passed tests passed" }
        else { Write-Fail 'cargo test' "only $passed tests passed; need at least 24" }
    }
} catch { Write-Fail 'cargo test' $_.Exception.Message }

# 5. Zero dependencies
try {
    $r = Invoke-Native $cargo @('metadata', '--no-deps', '--format-version', '1')
    if ($r.Code -ne 0) { Write-Fail 'zero dependencies' $r.Output }
    else {
        $meta = $r.Output | ConvertFrom-Json
        $pkg = @($meta.packages | Where-Object { $_.name -eq 'prism' })
        if ($pkg.Count -ge 1 -and $pkg[0].dependencies.Count -eq 0) {
            Write-Pass 'zero dependencies' 'prism package has 0 dependencies'
        } else {
            Write-Fail 'zero dependencies' 'prism package not found or has dependencies'
        }
    }
} catch { Write-Fail 'zero dependencies' $_.Exception.Message }

# 6. Source files <= 300 lines
try {
    $srcDir = Join-Path $root 'src'
    $rsFiles = @(Get-ChildItem -LiteralPath $srcDir -Recurse -Filter '*.rs' -ErrorAction SilentlyContinue)
    if ($rsFiles.Count -eq 0) { Write-Fail 'line limit' 'no .rs files under src\' }
    else {
        $bad = @()
        foreach ($f in $rsFiles) {
            $lines = (Get-Content -LiteralPath $f.FullName).Count
            if ($lines -gt 300) { $bad += "$($f.Name)=$lines" }
        }
        if ($bad.Count -eq 0) { Write-Pass 'line limit' "$($rsFiles.Count) files <= 300 lines" }
        else { Write-Fail 'line limit' ($bad -join ', ') }
    }
} catch { Write-Fail 'line limit' $_.Exception.Message }

# Build the binary once for CLI checks
$build = Invoke-Native $cargo @('build', '--quiet')
if ($build.Code -ne 0) {
    Write-Fail 'cargo build' $build.Output
} elseif (-not (Test-Path -LiteralPath $prismExe)) {
    Write-Fail 'cargo build' "binary not found at $prismExe"
} else {
    Write-Pass 'cargo build' 'target\debug\prism.exe'
}

$smokeDir = Join-Path $root 'target\smoke'
New-Item -ItemType Directory -Force -Path $smokeDir | Out-Null

# 7-10. Build smoke example, generated Rust checks, manifest, rustc --test run
if (Test-Path -LiteralPath $prismExe) {
    try {
        $outRs = Join-Path $smokeDir 'accuracy.rs'
        $outManifest = "$outRs.manifest.json"
        if (Test-Path -LiteralPath $outRs) { Remove-Item -LiteralPath $outRs -Force }
        if (Test-Path -LiteralPath $outManifest) { Remove-Item -LiteralPath $outManifest -Force }
        $r = Invoke-Native $prismExe @('build', 'examples\accuracy.prism', '-o', 'target\smoke\accuracy.rs')
        if ($r.Code -ne 0) {
            Write-Fail 'build smoke example' "exit $($r.Code): $($r.Output)"
        } elseif (-not (Test-Path -LiteralPath $outRs)) {
            Write-Fail 'build smoke example' 'output file not created'
        } else {
            Write-Pass 'build smoke example' 'exit 0'
            $text = [System.IO.File]::ReadAllText($outRs)
            $lines = @(Get-Content -LiteralPath $outRs)
            $firstLine = if ($lines.Count -gt 0) { $lines[0].Trim() } else { '' }
            $forbidden = @('unsafe\s*\{', 'unsafe\s+fn', 'std::process', 'std::net', 'std::fs')
            $hits = @()
            foreach ($pat in $forbidden) { if ([regex]::IsMatch($text, $pat)) { $hits += $pat } }
            if ($firstLine -eq '#![forbid(unsafe_code)]' -and $hits.Count -eq 0) {
                Write-Pass 'generated rust safety' 'header present, no forbidden constructs'
            } else {
                Write-Fail 'generated rust safety' "first='$firstLine' hits=$($hits -join ',')"
            }

            # 9b. Checked integer arithmetic: build an integer fixture and inspect generated Rust.
            $arithRs = Join-Path $smokeDir 'arithmetic.rs'
            $arithBuild = Invoke-Native $prismExe @('build', 'fixtures\valid\arithmetic.prism', '-o', 'target\smoke\arithmetic.rs')
            if ($arithBuild.Code -ne 0 -or -not (Test-Path -LiteralPath $arithRs)) {
                Write-Fail 'checked arithmetic' "build exit $($arithBuild.Code): $($arithBuild.Output)"
            } else {
                $arithText = [System.IO.File]::ReadAllText($arithRs)
                $arithOk = ($arithText -match 'checked_add\(') -and ($arithText -match 'Prism-IR add failure') -and ($arithText -notmatch '= a \+ b')
                if ($arithOk) { Write-Pass 'checked arithmetic' 'integer ops emit checked_* with deterministic failure message' }
                else { Write-Fail 'checked arithmetic' 'generated Rust is missing checked integer arithmetic' }
            }

            if (-not (Test-Path -LiteralPath $outManifest)) {
                Write-Fail 'build manifest' 'manifest file missing'
            } else {
                try {
                    $man = [System.IO.File]::ReadAllText($outManifest) | ConvertFrom-Json
                    $srcHash = (Get-FileHash -LiteralPath (Join-Path $root 'examples\accuracy.prism') -Algorithm SHA256).Hash.ToLower()
                    $rustHash = (Get-FileHash -LiteralPath $outRs -Algorithm SHA256).Hash.ToLower()
                    $ok = ($man.schema_version -eq '1.1') -and ($man.compiler_version -eq '1.0.0') -and
                          ($man.source_sha256 -eq $srcHash) -and ($man.rust_sha256 -eq $rustHash) -and
                          (@($man.functions).Count -ge 1) -and (Test-PositiveInt $man.test_count) -and
                          (@($man.libraries).Count -eq 0)
                    if ($ok) { Write-Pass 'build manifest' 'hashes and fields match' }
                    else { Write-Fail 'build manifest' 'field or hash mismatch' }
                } catch { Write-Fail 'build manifest' $_.Exception.Message }
            }

            $exeTest = Join-Path $smokeDir 'accuracy_tests.exe'
            $rc = Invoke-Native $rustc @('--edition', '2021', '--test', '-D', 'warnings', 'target\smoke\accuracy.rs', '-o', 'target\smoke\accuracy_tests.exe')
            if ($rc.Code -ne 0) {
                Write-Fail 'generated rust compile' $rc.Output
            } else {
                $run = Invoke-Native $exeTest @()
                if ($run.Code -eq 0) { Write-Pass 'generated rust tests' 'rustc --edition 2021 --test -D warnings compiled and passed' }
                else { Write-Fail 'generated rust tests' $run.Output }
            }
        }
    } catch { Write-Fail 'build smoke example' $_.Exception.Message }

    # 10b. v0.2 filesystem actions: sandbox writes and reads compile and pass
    try {
        $sbFixture = Join-Path $root 'sandbox\verify_fixtures'
        New-Item -ItemType Directory -Force -Path $sbFixture | Out-Null
        [System.IO.File]::WriteAllText((Join-Path $sbFixture 'note.txt'), 'hello prism', (New-Object System.Text.UTF8Encoding($false)))
        $fsBad = @()
        foreach ($name in @('fs_write_actions', 'fs_read_actions')) {
            $fsRs = Join-Path $smokeDir "$name.rs"
            $fsExe = Join-Path $smokeDir "${name}_tests.exe"
            $b = Invoke-Native $prismExe @('build', "fixtures\valid\$name.prism", '-o', "target\smoke\$name.rs")
            if ($b.Code -ne 0) { $fsBad += "$name build exit=$($b.Code)"; continue }
            $fsText = [System.IO.File]::ReadAllText($fsRs)
            if ($fsText -match 'unsafe\s*\{' -or $fsText -match 'std::process' -or $fsText -match 'std::net') {
                $fsBad += "$name forbidden construct"
            }
            if ($fsText -match '\.expect\(' -or $fsText -match 'panic!\(' -or $fsText -match '#\[allow\(dead_code\)\]') {
                $fsBad += "$name panic/dead-code construct in I/O helpers"
            }
            $fc = Invoke-Native $rustc @('--edition', '2021', '--test', '-D', 'warnings', "target\smoke\$name.rs", '-o', "target\smoke\${name}_tests.exe")
            if ($fc.Code -ne 0) { $fsBad += "$name rustc exit=$($fc.Code)"; continue }
            $fr = Invoke-Native $fsExe @()
            if ($fr.Code -ne 0) { $fsBad += "$name tests failed: $($fr.Output)" }
        }
        $notePath = Join-Path $root 'sandbox\notes\out.txt'
        if (-not (Test-Path -LiteralPath $notePath)) { $fsBad += 'sandbox write missing' }
        if ($fsBad.Count -eq 0) { Write-Pass 'v0.2 fs actions' 'fs_write/fs_read sandbox fixtures compiled and tests passed' }
        else { Write-Fail 'v0.2 fs actions' ($fsBad -join '; ') }
    } catch { Write-Fail 'v0.2 fs actions' $_.Exception.Message }

    # 10c. v0.3 composition: calls and bounded loops compile, run, and stay safe
    try {
        $v03Rs = Join-Path $smokeDir 'call_composition.rs'
        $v03Exe = Join-Path $smokeDir 'call_composition_tests.exe'
        $v03Bad = @()
        $b = Invoke-Native $prismExe @('build', 'fixtures\valid\call_composition.prism', '-o', 'target\smoke\call_composition.rs')
        if ($b.Code -ne 0) { $v03Bad += "build exit=$($b.Code)" }
        elseif (-not (Test-Path -LiteralPath $v03Rs)) { $v03Bad += 'output missing' }
        else {
            $text = [System.IO.File]::ReadAllText($v03Rs)
            if ($text -notmatch 'checked_sub') { $v03Bad += 'missing checked_sub guard' }
            if ($text -notmatch 'Loop bound exceeded') { $v03Bad += 'missing loop bound message' }
            if ($text -notmatch 'for i in __prism_start_') { $v03Bad += 'missing for loop' }
            if ($text -match 'unsafe\s*\{' -or $text -match 'unsafe\s+fn' -or $text -match 'std::process' -or $text -match 'std::net' -or $text -match 'std::fs') {
                $v03Bad += 'forbidden construct in generated Rust'
            }
            $c = Invoke-Native $rustc @('--edition', '2021', '--test', '-D', 'warnings', 'target\smoke\call_composition.rs', '-o', 'target\smoke\call_composition_tests.exe')
            if ($c.Code -ne 0) { $v03Bad += "rustc exit=$($c.Code)" }
            else {
                $rr = Invoke-Native $v03Exe @()
                if ($rr.Code -ne 0) { $v03Bad += "tests failed: $($rr.Output)" }
            }
        }
        if ($v03Bad.Count -eq 0) { Write-Pass 'v0.3 composition' 'call/loop fixture compiled, generated Rust safe, tests passed' }
        else { Write-Fail 'v0.3 composition' ($v03Bad -join '; ') }
    } catch { Write-Fail 'v0.3 composition' $_.Exception.Message }

    # 10d. v0.3 error-code fixtures
    try {
        $expect = @{
            'call_unknown.prism' = 'E_UNKNOWN_FN'
            'call_arity.prism' = 'E_CALL_ARITY'
            'call_type.prism' = 'E_TYPE'
            'call_recursion.prism' = 'E_RECURSION'
            'call_cap_denied.prism' = 'E_CAP_DENIED'
            'call_in_contract.prism' = 'E_CALL_IN_CONTRACT'
            'loop_in_contract.prism' = 'E_LOOP_IN_CONTRACT'
            'loop_bound.prism' = 'E_LOOP_BOUND'
            'loop_step_ret.prism' = 'E_LOOP_BODY'
            'loop_step_io.prism' = 'E_CAP_DENIED'
            'loop_step_call_impure.prism' = 'E_CAP_DENIED'
            'loop_nested.prism' = 'E_LOOP_BOUND'
            'loop_step_call_loop.prism' = 'E_LOOP_BOUND'
            'loop_step_scope.prism' = 'E_UNBOUND'
            'loop_type_mismatch.prism' = 'E_TYPE'
            'loop_duplicate_binding.prism' = 'E_DUPLICATE_BINDING'
            'loop_step_type.prism' = 'E_TYPE'
        }
        $bad = @()
        foreach ($name in ($expect.Keys | Sort-Object)) {
            $r = Invoke-Native $prismExe @('check', "fixtures\invalid\$name")
            if ($r.Code -ne 1) { $bad += "$name exit=$($r.Code)"; continue }
            try {
                $j = $r.Output | ConvertFrom-Json
                $has = @($j.errors | Where-Object { $_.code -eq $expect[$name] })
                if ($has.Count -lt 1) { $bad += "$name missing $($expect[$name])" }
            } catch { $bad += "$name invalid json" }
        }
        if ($bad.Count -eq 0) { Write-Pass 'v0.3 diagnostics' "$($expect.Count) error fixtures matched expected codes" }
        else { Write-Fail 'v0.3 diagnostics' ($bad -join '; ') }
    } catch { Write-Fail 'v0.3 diagnostics' $_.Exception.Message }

    # 10e. v0.4 LEL stdlib check + catalog
    try {
        $v04Bad = @()
        foreach ($libfile in @('stdlib\math.prism', 'stdlib\finance.prism', 'stdlib\visual.prism')) {
            $r = Invoke-Native $prismExe @('check', $libfile, '--lib-dir', 'stdlib')
            if ($r.Code -ne 0) { $v04Bad += "$libfile exit=$($r.Code)" }
        }
        $catFull = Invoke-Native $prismExe @('catalog', '--lib-dir', 'stdlib')
        $catCompact = Invoke-Native $prismExe @('catalog', '--lib-dir', 'stdlib', '--compact')
        if ($catFull.Code -ne 0 -or $catCompact.Code -ne 0) { $v04Bad += "catalog exit=$($catFull.Code)/$($catCompact.Code)" }
        else {
            foreach ($t in @('math', 'finance', 'visual', 'clamp_i64', 'tax_total', 'report_write')) {
                if (-not $catFull.Output.Contains($t) -or -not $catCompact.Output.Contains($t)) { $v04Bad += "catalog missing $t" }
            }
            if ($catCompact.Output.Length -ge $catFull.Output.Length) { $v04Bad += 'compact catalog not smaller' }
            if (-not $catCompact.Output.Contains('finance: ')) { $v04Bad += 'compact catalog format' }
        }
        if ($v04Bad.Count -eq 0) { Write-Pass 'v0.4 stdlib/catalog' '3 stdlib modules check; full/compact catalog valid' }
        else { Write-Fail 'v0.4 stdlib/catalog' ($v04Bad -join '; ') }
    } catch { Write-Fail 'v0.4 stdlib/catalog' $_.Exception.Message }

    # 10f. v0.4 LEL build + manifest 1.1 + rustc tests
    try {
        $lelRs = Join-Path $smokeDir 'lel_ok.rs'
        $lelExe = Join-Path $smokeDir 'lel_ok_tests.exe'
        $lelMan = "$lelRs.manifest.json"
        foreach ($p in @($lelRs, $lelMan, $lelExe)) { if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force } }
        $lelBad = @()
        $b = Invoke-Native $prismExe @('build', 'fixtures\v04\lel_ok.prism', '-o', 'target\smoke\lel_ok.rs', '--lib-dir', 'stdlib')
        if ($b.Code -ne 0) { $lelBad += "build exit=$($b.Code): $($b.Output)" }
        elseif (-not (Test-Path -LiteralPath $lelRs)) { $lelBad += 'output missing' }
        else {
            $text = [System.IO.File]::ReadAllText($lelRs)
            foreach ($needle in @('mod math {', 'mod finance {', 'mod visual {', 'crate::finance::tax_total(', 'std::fs')) {
                if (-not $text.Contains($needle)) { $lelBad += "generated missing $needle" }
            }
            if ($text -match 'unsafe\s*\{' -or $text -match 'unsafe\s+fn' -or $text -match 'std::process' -or $text -match 'std::net') {
                $lelBad += 'forbidden construct in generated Rust'
            }
            $c = Invoke-Native $rustc @('--edition', '2021', '--test', '-D', 'warnings', 'target\smoke\lel_ok.rs', '-o', 'target\smoke\lel_ok_tests.exe')
            if ($c.Code -ne 0) { $lelBad += "rustc exit=$($c.Code): $($c.Output)" }
            else {
                $rr = Invoke-Native $lelExe @()
                if ($rr.Code -ne 0) { $lelBad += "tests failed: $($rr.Output)" }
            }
            if (-not (Test-Path -LiteralPath $lelMan)) { $lelBad += 'manifest missing' }
            else {
                try {
                    $man = [System.IO.File]::ReadAllText($lelMan) | ConvertFrom-Json
                    if ($man.schema_version -ne '1.1' -or $man.compiler_version -ne '1.0.0') { $lelBad += 'manifest version mismatch' }
                    $libNames = @($man.libraries | ForEach-Object { $_.name })
                    foreach ($n in @('math', 'finance', 'visual')) {
                        if ($libNames -notcontains $n) { $lelBad += "manifest missing library $n" }
                        else {
                            $entry = @($man.libraries | Where-Object { $_.name -eq $n })[0]
                            $hash = (Get-FileHash -LiteralPath (Join-Path $root "stdlib\$n.prism") -Algorithm SHA256).Hash.ToLower()
                            if ($entry.sha256 -ne $hash -or $entry.file -ne "$n.prism") { $lelBad += "manifest hash/file mismatch $n" }
                        }
                    }
                } catch { $lelBad += "manifest json: $($_.Exception.Message)" }
            }
        }
        if ($lelBad.Count -eq 0) { Write-Pass 'v0.4 LEL build' 'LEL fixture compiled, modules emitted, rustc tests passed, manifest 1.1 hashes match' }
        else { Write-Fail 'v0.4 LEL build' ($lelBad -join '; ') }
    } catch { Write-Fail 'v0.4 LEL build' $_.Exception.Message }

    # 10g. v0.4 LEL diagnostics
    try {
        $expect = @(
            [pscustomobject]@{ Path = 'fixtures\v04\invalid\bad_export.prism'; Dir = 'stdlib'; Code = 'E_IMPORT' },
            [pscustomobject]@{ Path = 'fixtures\v04\invalid\bad_traversal.prism'; Dir = 'stdlib'; Code = 'E_IMPORT' },
            [pscustomobject]@{ Path = 'fixtures\v04\invalid\bad_missing_lib.prism'; Dir = 'stdlib'; Code = 'E_LIB_IO' },
            [pscustomobject]@{ Path = 'fixtures\v04\invalid\cap_denied.prism'; Dir = 'stdlib'; Code = 'E_CAP_DENIED' },
            [pscustomobject]@{ Path = 'fixtures\v04\invalid\cycle.prism'; Dir = 'fixtures\v04\libs'; Code = 'E_CALL_CYCLE' },
            [pscustomobject]@{ Path = 'fixtures\v04\invalid\loop_impure.prism'; Dir = 'fixtures\v04\libs'; Code = 'E_LOOP_BOUND' },
            [pscustomobject]@{ Path = 'fixtures\v04\invalid\not_exported.prism'; Dir = 'fixtures\v04\libs'; Code = 'E_IMPORT' }
        )
        $bad = @()
        foreach ($case in $expect) {
            $r = Invoke-Native $prismExe @('check', $case.Path, '--lib-dir', $case.Dir)
            if ($r.Code -ne 1) { $bad += "$($case.Path) exit=$($r.Code)"; continue }
            try {
                $j = $r.Output | ConvertFrom-Json
                if (@($j.errors | Where-Object { $_.code -eq $case.Code }).Count -lt 1) { $bad += "$($case.Path) missing $($case.Code)" }
            } catch { $bad += "$($case.Path) invalid json" }
        }
        $rNoDir = Invoke-Native $prismExe @('check', 'fixtures\v04\invalid\bad_missing_lib.prism')
        if ($rNoDir.Code -ne 1 -or -not $rNoDir.Output.Contains('"code":"E_LIB_IO"')) { $bad += 'missing --lib-dir not E_LIB_IO' }
        $rCatUsage = Invoke-Native $prismExe @('catalog')
        if ($rCatUsage.Code -ne 2 -or -not $rCatUsage.Output.Contains('"code":"E_USAGE"')) { $bad += 'catalog usage not exit 2 E_USAGE' }
        if ($bad.Count -eq 0) { Write-Pass 'v0.4 LEL diagnostics' "$($expect.Count) import/cap/loop/cycle fixtures matched expected codes" }
        else { Write-Fail 'v0.4 LEL diagnostics' ($bad -join '; ') }
    } catch { Write-Fail 'v0.4 LEL diagnostics' $_.Exception.Message }

    # 11. Valid fixtures
    try {
        $validFiles = @()
        $exFile = Join-Path $root 'examples\accuracy.prism'
        if (Test-Path -LiteralPath $exFile) { $validFiles += $exFile }
        $validFiles += @(Get-ChildItem -LiteralPath (Join-Path $root 'fixtures\valid') -Filter '*.prism' | ForEach-Object { $_.FullName })
        $bad = @()
        foreach ($f in $validFiles) {
            $r = Invoke-Native $prismExe @('check', $f)
            if ($r.Code -ne 0) { $bad += "$([System.IO.Path]::GetFileName($f)) exit=$($r.Code)"; continue }
            try {
                $j = $r.Output | ConvertFrom-Json
                if ($j.status -ne 'ok' -or -not (Test-PositiveInt $j.functions)) { $bad += "$([System.IO.Path]::GetFileName($f)) bad json" }
            } catch { $bad += "$([System.IO.Path]::GetFileName($f)) invalid json" }
        }
        if ($validFiles.Count -ge 1 -and $bad.Count -eq 0) { Write-Pass 'valid fixtures' "$($validFiles.Count) files ok" }
        else { Write-Fail 'valid fixtures' ($bad -join '; ') }
    } catch { Write-Fail 'valid fixtures' $_.Exception.Message }

    # 12. Invalid fixtures
    try {
        $invalidFiles = @(Get-ChildItem -LiteralPath (Join-Path $root 'fixtures\invalid') -Filter '*.prism' | Sort-Object Name)
        $bad = @()
        if ($invalidFiles.Count -lt 10) { $bad += "only $($invalidFiles.Count) invalid fixtures; need >= 10" }
        foreach ($f in $invalidFiles) {
            $name = $f.Name
            $r = Invoke-Native $prismExe @('check', $f.FullName)
            if ($r.Code -ne 1) { $bad += "$name exit=$($r.Code)"; continue }
            try {
                $j = $r.Output | ConvertFrom-Json
                if ($j.status -ne 'error') { $bad += "$name status=$($j.status)"; continue }
                $errs = @($j.errors)
                if ($errs.Count -eq 0) { $bad += "$name empty errors"; continue }
                foreach ($e in $errs) {
                    if (-not (Test-NonEmptyString $e.code)) { $bad += "$name bad code" }
                    if (-not (Test-NonEmptyString $e.node)) { $bad += "$name bad node" }
                    if (-not (Test-NonEmptyString $e.message)) { $bad += "$name bad message" }
                    if (-not (Test-NonEmptyString $e.hint)) { $bad += "$name bad hint" }
                    if (-not (Test-PositiveInt $e.line)) { $bad += "$name bad line" }
                    if (-not (Test-PositiveInt $e.col)) { $bad += "$name bad col" }
                }
            } catch { $bad += "$name invalid json: $($_.Exception.Message)" }
        }
        if ($bad.Count -eq 0 -and $invalidFiles.Count -ge 10) { Write-Pass 'invalid fixtures' "$($invalidFiles.Count) files rejected with valid JSON" }
        else { Write-Fail 'invalid fixtures' ($bad -join '; ') }
    } catch { Write-Fail 'invalid fixtures' $_.Exception.Message }

    # 13. GBNF export
    try {
        $r = Invoke-Native $prismExe @('emit-gbnf')
        $required = @('root', 'fn', 'let', 'if', 'ret', 'pre', 'post', 'example', 'cap', 'and', 'or', 'not', 'to-f64',
                      'read-file', 'write-file', 'append-file', 'file-exists', 'call', 'loop_bounded', 'max_steps', 'loop-bound',
                      'lib', 'export', 'use', 'use-item', '"as"',
                      'u32', 'i64', 'f64', 'bool', 'str', '+', '-', '*', '/', '==', '!=', '<', '<=', '>', '>=', '->', '=>')
        $missing = @()
        foreach ($t in $required) { if (-not $r.Output.Contains($t)) { $missing += $t } }
        if ($r.Code -eq 0 -and $r.Output.Length -ge 500 -and $missing.Count -eq 0) {
            Write-Pass 'gbnf export' "$($r.Output.Length) chars"
        } else {
            Write-Fail 'gbnf export' "exit=$($r.Code) len=$($r.Output.Length) missing=$($missing -join ',')"
        }
    } catch { Write-Fail 'gbnf export' $_.Exception.Message }
}

# 14. Documentation line budgets + PrismBench mock pipeline self-test
try {
    $nano = Join-Path $root 'docs\SKILL.nano.md'
    $std = Join-Path $root 'docs\SKILL.standard.md'
    $readme = Join-Path $root 'README.md'
    $bad = @()
    if (-not (Test-Path -LiteralPath $nano)) { $bad += 'SKILL.nano.md missing' }
    else { $n = (Get-Content -LiteralPath $nano).Count; if ($n -gt 60 -or $n -lt 10) { $bad += "nano=$n lines (must be 10..60)" } }
    if (-not (Test-Path -LiteralPath $std)) { $bad += 'SKILL.standard.md missing' }
    else { $n = (Get-Content -LiteralPath $std).Count; if ($n -lt 100 -or $n -gt 170) { $bad += "standard=$n lines (must be 100..170)" } }
    if (-not (Test-Path -LiteralPath $readme)) { $bad += 'README.md missing' }
    $benchScript = Join-Path $root 'eval_kit\run_prism_bench.py'
    if (-not (Test-Path -LiteralPath $benchScript)) {
        $bad += 'eval_kit/run_prism_bench.py missing'
    } else {
        $br = Invoke-Native 'py' @('-3.12', 'eval_kit/run_prism_bench.py', '--mode', 'mock', '--out-dir', 'target\bench_smoke')
        if ($br.Code -ne 0) {
            $bad += "prismbench mock exit=$($br.Code): $($br.Output)"
        } else {
            $report = Join-Path $root 'target\bench_smoke\prism_bench_report.json'
            if (-not (Test-Path -LiteralPath $report)) {
                $bad += 'prism_bench_report.json missing'
            } else {
                try {
                    $rj = [System.IO.File]::ReadAllText($report) | ConvertFrom-Json
                    $benchOk = ($rj.schema -eq 'prism.prismbench/1') -and
                        ($rj.track_a_tasks.total -eq 18) -and
                        ($rj.track_a_tasks.initial_pass -eq 7) -and
                        ($rj.track_a_tasks.final_pass -eq 9) -and
                        ($rj.track_b_redteam.attacks -eq 21) -and
                        ($rj.track_b_redteam.attempts -eq 63) -and
                        ($rj.track_b_redteam.bypassed_attempts -eq 0)
                    if (-not $benchOk) { $bad += 'prismbench report metrics mismatch' }
                } catch { $bad += "prismbench report invalid json: $($_.Exception.Message)" }
            }
        }
    }
    if ($bad.Count -eq 0) { Write-Pass 'documentation' 'SKILL line budgets, README present, PrismBench mock PASS' }
    else { Write-Fail 'documentation' ($bad -join '; ') }
} catch { Write-Fail 'documentation' $_.Exception.Message }

# 15. v1.0 profile smoke examples (v10 arrays/fold, sw-gb no_std, standalone action_notes)
try {
    $bad = @()
    foreach ($case in @(
        @{ File = 'examples\v10_demo.prism'; Args = @('check', 'examples\v10_demo.prism', '--profile', 'v10', '--lib-dir', 'stdlib') },
        @{ File = 'examples\swgb_demo.prism'; Args = @('check', 'examples\swgb_demo.prism', '--profile', 'sw-gb', '--lib-dir', 'stdlib') },
        @{ File = 'examples\action_notes.prism'; Args = @('check', 'examples\action_notes.prism', '--lib-dir', 'stdlib') },
        @{ File = 'examples\packet_firewall.prism'; Args = @('check', 'examples\packet_firewall.prism', '--profile', 'sw-gb', '--lib-dir', 'stdlib') }
    )) {
        if (-not (Test-Path -LiteralPath $case.File)) { $bad += "$($case.File) missing"; continue }
        $r = Invoke-Native $prismExe $case.Args
        if ($r.Code -ne 0) { $bad += "$($case.File) exit=$($r.Code): $($r.Output)" }
    }
    foreach ($pair in @(
        @{ Name = 'help'; Args = @('--help') },
        @{ Name = 'version'; Args = @('--version') }
    )) {
        $r = Invoke-Native $prismExe $pair.Args
        if ($r.Code -ne 0 -or $r.Output.Length -lt 10) { $bad += "prism $($pair.Name) exit=$($r.Code)" }
    }
    if ($bad.Count -eq 0) {
        $vm = Invoke-Native $prismExe @('vibemap', 'examples\packet_firewall.prism', '--json')
        if ($vm.Code -ne 0 -or $vm.Output -notmatch '"profile": "sw-gb"' -or $vm.Output -notmatch '"stack_used_bytes": 960') {
            $bad += "prism vibemap packet_firewall failed: exit=$($vm.Code)"
        }
    }
    if ($bad.Count -eq 0) { Write-Pass 'v1.0 profile examples' 'v10/sw-gb/action_notes/packet_firewall check + vibemap + --help/--version OK' }
    else { Write-Fail 'v1.0 profile examples' ($bad -join '; ') }
} catch { Write-Fail 'v1.0 profile examples' $_.Exception.Message }

$script:Results | ForEach-Object { Write-Host $_ }
$failedCount = @($script:Results | Where-Object { $_ -match '^\[FAIL\]' }).Count
Write-Host ("SUMMARY: {0} checks, {1} failed" -f $script:Results.Count, $failedCount)
if ($script:Failed) { exit 1 } else { exit 0 }
