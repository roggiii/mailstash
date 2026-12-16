# Formats, lints and tests. Says one line per step; only a failed step shows its output.
# The same checks as `cargo xtask ci`, except that it formats instead of only looking.
Set-Location (Split-Path $PSScriptRoot)

$steps = [ordered]@{
    format = 'cargo fmt --all'
    lint   = 'cargo clippy --workspace --all-targets -- -D warnings'
    test   = 'cargo test --workspace'
}

foreach ($name in $steps.Keys) {
    # Through cmd: PowerShell 5 would turn every line cargo writes to stderr into an error.
    $output = cmd /c "$($steps[$name]) 2>&1"
    if ($LASTEXITCODE -ne 0) {
        "FAILED $name"
        $wanted = $output | Select-String -Pattern '^error|^warning|panicked at|FAILED' -Context 0, 8
        if ($wanted) { $wanted | Select-Object -First 8 | Out-String -Width 160 }
        else { $output | Select-Object -Last 30 }
        exit 1
    }
    "ok $name"
}
