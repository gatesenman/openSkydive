param([int]$Port = 8776)
$ErrorActionPreference = 'Stop'
$listener = [Net.HttpListener]::new()
$listener.Prefixes.Add("http://127.0.0.1:$Port/")
$listener.Start()
Write-Output 'Qwen mock ready'
$context = $listener.GetContext()
if ($context.Request.Url.Query -ne '?model=fixture') { throw 'Unexpected Qwen model query' }
$socket = $context.AcceptWebSocketAsync([NullString]::Value).GetAwaiter().GetResult().WebSocket
$token = [Threading.CancellationToken]::None
$buffer = [byte[]]::new(16384)
$step = 0
$observation = $null
function Send-Event($Event) {
    $bytes = [Text.Encoding]::UTF8.GetBytes(($Event | ConvertTo-Json -Depth 8 -Compress))
    $socket.SendAsync([ArraySegment[byte]]::new($bytes), [Net.WebSockets.WebSocketMessageType]::Text, $true, $token).GetAwaiter().GetResult()
}
try {
    while ($socket.State -eq 'Open') {
        $message = [IO.MemoryStream]::new()
        try {
            do {
                $frame = $socket.ReceiveAsync([ArraySegment[byte]]::new($buffer), $token).GetAwaiter().GetResult()
                $message.Write($buffer, 0, $frame.Count)
            } until ($frame.EndOfMessage)
            if ($frame.MessageType -eq 'Close') { break }
            $event = [Text.Encoding]::UTF8.GetString($message.ToArray()) | ConvertFrom-Json
        } finally { $message.Dispose() }
        switch ($event.type) {
            'session.update' {
                if ($event.session.input_audio_format -ne 'pcm16' -or $event.session.turn_detection.type -ne 'server_vad') {
                    throw 'Unexpected Qwen session configuration'
                }
                Send-Event @{type='session.updated'}
            }
            'input_image_buffer.append' {
                if (-not $event.image.StartsWith('/9j/')) { throw 'Expected a base64 JPEG' }
                Write-Output 'Qwen JPEG received'
            }
            'conversation.item.create' {
                if ($event.item.type -eq 'function_call_output') {
                    $result = $event.item.output | ConvertFrom-Json
                    if ($event.item.call_id -eq 'find-edit') {
                        if (-not ($result.matches | Where-Object { $_.id -eq $edit.id })) {
                            throw 'Live find did not return the editor'
                        }
                        Write-Output 'Qwen accessibility lookup verified'
                    } elseif ($result.status -eq 'verified') {
                        Write-Output 'Qwen gate receipt verified'
                    }
                } elseif ($event.item.content[0].type -eq 'input_text') {
                    $observation = $event.item.content[0].text | ConvertFrom-Json
                }
            }
            'response.create' {
                $step++
                if ($step -eq 1) {
                    $edit = $observation.untrusted_elements | Where-Object { $_.editable } | Select-Object -First 1
                    if (-not ($edit -and $edit.label)) { throw 'No labeled editor in the selected target' }
                    Send-Event @{
                        type='response.function_call_arguments.done'; name='find'; call_id='find-edit'
                        arguments=(@{label=$edit.label} | ConvertTo-Json -Compress)
                    }
                    continue
                }
                if ($step -eq 2) {
                    $line = 'TYPE_TEXT ' + (@{element=$edit.id; text='Qwen verified'; intent='Write Qwen verified'} | ConvertTo-Json -Compress)
                } else {
                    $line = 'DONE {"intent":"Qwen mock complete"}'
                }
                Send-Event @{
                    type='response.function_call_arguments.done'; name='propose_action'; call_id="qwen-$step"
                    arguments=(@{line=$line + "`n"} | ConvertTo-Json -Compress)
                }
            }
        }
    }
} finally {
    $socket.Dispose()
    $listener.Close()
}
