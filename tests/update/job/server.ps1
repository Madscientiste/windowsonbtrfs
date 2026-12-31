# Plays GitHub on this computer. It writes down each request with all its headers. The list has the versions in list.txt.
$ErrorActionPreference = 'Stop'
$server = New-Object Net.HttpListener
$server.Prefixes.Add('http://127.0.0.1:8080/')
$server.Start()
'ready' | Set-Content "$PSScriptRoot\ready.txt"
while ($true) {
    $talk = $server.GetContext()
    $path = $talk.Request.Url.AbsolutePath
    $headers = $talk.Request.Headers.AllKeys | Sort-Object | ForEach-Object { "$_=$($talk.Request.Headers[$_])" }
    "$($talk.Request.HttpMethod) $path $($headers -join ' ')" | Add-Content "$PSScriptRoot\requests.txt"
    $data = $null
    if ($path -like '/repos/*/releases') {
        $pages = Get-Content "$PSScriptRoot\list.txt" | ForEach-Object {
            "{`"tag_name`":`"v$_`",`"draft`":false,`"assets`":[{`"name`":`"update.json`"},{`"name`":`"update.json.minisig`"}]}"
        }
        $data = [Text.Encoding]::UTF8.GetBytes("[$($pages -join ',')]")
    } elseif ($path -match '/releases/download/(v[0-9.]+)/([a-z.-]+)$') {
        $file = "$PSScriptRoot\releases\$($Matches[1])\$($Matches[2])"
        if (Test-Path $file) { $data = [IO.File]::ReadAllBytes($file) }
    }
    if ($data) { $talk.Response.OutputStream.Write($data, 0, $data.Length) } else { $talk.Response.StatusCode = 404 }
    $talk.Response.Close()
}
