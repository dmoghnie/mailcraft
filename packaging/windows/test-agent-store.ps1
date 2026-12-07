#Requires -Version 7.0
# Exercise an installed x64 agent-store helper with synthetic sessions and a fresh database.
param([Parameter(Mandatory)][string] $Helper)
$ErrorActionPreference = 'Stop'
$Helper = (Resolve-Path -LiteralPath $Helper).Path
$Root = Join-Path ([IO.Path]::GetTempPath()) ("mailcraft-store-" + [guid]::NewGuid().ToString('N'))
$Db = Join-Path $Root 'cluster'
New-Item -ItemType Directory -Path $Root | Out-Null
$script:Worker = $null
$script:Sequence = 0

function Start-Store {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $Helper
    $start.ArgumentList.Add($Db)
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.CreateNoWindow = $true
    $script:Worker = [Diagnostics.Process]::Start($start)
}
function Request([string]$Method, [hashtable]$Parameters) {
    $script:Sequence++
    $payload = @{jsonrpc='2.0';id=$script:Sequence;method=$Method;params=$Parameters} | ConvertTo-Json -Depth 10 -Compress
    $script:Worker.StandardInput.WriteLine($payload)
    $script:Worker.StandardInput.Flush()
    $read = $script:Worker.StandardOutput.ReadLineAsync()
    if (!$read.Wait(60000) -or !$read.Result) { throw 'The helper did not reply' }
    $answer = $read.Result | ConvertFrom-Json
    if ($answer.id -ne $script:Sequence -or $answer.error) { throw 'Invalid helper reply' }
    return $answer.result
}
function Call([string]$Tool, [hashtable]$Arguments, [bool]$Denied=$false) {
    $out = Request 'tools/call' @{name=$Tool;arguments=$Arguments}
    if ([bool]$out.isError -ne $Denied) { throw "Unexpected result for $Tool" }
    if (!$Denied) { return ($out.content[0].text | ConvertFrom-Json) }
}
function Stop-Store {
    if (!$script:Worker) { return }
    $parentId = $script:Worker.Id
    $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$parentId" | Where-Object { $_.ExecutablePath -eq $Helper })
    $script:Worker.StandardInput.Close()
    if (!$script:Worker.WaitForExit(10000)) {
        $script:Worker.Kill($true)
        $script:Worker.WaitForExit()
        throw 'The helper did not exit on EOF'
    }
    if ($script:Worker.ExitCode -ne 0) { throw 'The helper exited unsuccessfully' }
    foreach ($dbWorker in $children) {
        $left = Get-CimInstance Win32_Process -Filter "ProcessId=$($dbWorker.ProcessId)"
        if ($left -and $left.CreationDate -eq $dbWorker.CreationDate -and $left.ExecutablePath -eq $Helper) {
            throw 'The fixture database worker survived helper shutdown'
        }
    }
    $script:Worker.Dispose()
    $script:Worker = $null
    if ([IO.File]::Exists((Join-Path $Db 'mailcraft-helper.lock'))) {
        $file = [IO.File]::Open((Join-Path $Db 'mailcraft-helper.lock'),'Open','ReadWrite','None')
        $file.Dispose()
    }
}
try {
    Start-Store
    $null = Request 'initialize' @{}
    $a=Call 'start_session' @{agent='sample-a';run='first'}
    $b=Call 'start_session' @{agent='sample-b';run='second'}
    $aArgs=@{session=$a.session;credential=$a.credential}
    $bArgs=@{session=$b.session;credential=$b.credential}
    $room=Call 'create_conversation' ($aArgs+@{recipients=@($b.session)})
    $message=Call 'send_message' ($aArgs+@{conversation=$room.conversation;request='synthetic-first-send';body='fixture message'})
    $memory=Call 'remember' ($aArgs+@{model='fixture';body='local test memory';embedding=@(1,0)})
    Stop-Store
    Start-Store
    $null = Request 'initialize' @{}
    $messages=Call 'read_messages' ($bArgs+@{conversation=$room.conversation;after=0;limit=20})
    if ($messages.messages.Count -ne 1 -or $messages.messages[0].id -ne $message.message) { throw 'Committed message did not survive restart' }
    $query=@{model='fixture';embedding=@(1,0);limit=4}
    $mine=Call 'nearest' ($aArgs+$query)
    $other=Call 'nearest' ($bArgs+$query)
    if ($mine.memories.Count -ne 1 -or $other.memories.Count -ne 0) { throw 'Vector results did not stay within their session' }
    $null=Call 'nearest' (@{session=$a.session;credential=$b.credential}+$query) $true
    $events=Call 'events' ($aArgs+@{after=0;limit=20})
    if ($events.events.Count -lt 1) { throw 'No committed events returned' }
    Stop-Store
    Write-Output 'Passed session isolation, committed delivery, scoped vector recall, shutdown and reopen.'
} finally {
    try { Stop-Store } finally { Remove-Item -LiteralPath $Root -Recurse -Force }
}
