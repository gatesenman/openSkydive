param([ValidateRange(1, 30)][int]$Samples = 5)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$measurements = @()
Push-Location $root
try {
    cargo test -q -p openskydive-desktop --test brain_process --no-run
    if ($LASTEXITCODE) { throw 'Live benchmark build failed' }
    for ($i = 0; $i -lt $Samples; $i++) {
        $output = cargo test -q -p openskydive-desktop --test brain_process live_mocks_receive_changed_frames_and_tools_use_the_drive_gate -- --exact --nocapture
        if ($LASTEXITCODE) { throw "Live mock failed in sample $($i + 1)" }
        $rows = @($output | Where-Object { $_ -like '{"benchmark":"live-mock",*' } | ConvertFrom-Json)
        if ($rows.Count -ne 3 -or @($rows.provider | Sort-Object -Unique).Count -ne 3) {
            throw 'Expected one benchmark sample for each of the three mock providers'
        }
        $measurements += $rows
    }
    $measurements | Group-Object provider | ForEach-Object {
        $group = $_
        foreach ($metric in 'brain_spawn_handshake_ms', 'live_request_to_gated_proposal_and_audio_ms') {
            $sorted = @($group.Group | ForEach-Object { $_.$metric } | Sort-Object)
            [pscustomobject]@{
                scope = 'local-mock'
                provider = $group.Name
                metric = $metric
                samples = $group.Count
                p50 = [Math]::Round($sorted[[int][Math]::Ceiling($group.Count * .50) - 1], 2)
                p95 = [Math]::Round($sorted[[int][Math]::Ceiling($group.Count * .95) - 1], 2)
            } | ConvertTo-Json -Compress
        }
    }
} finally {
    Pop-Location
}
