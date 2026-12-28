#Requires -Version 7.0
[CmdletBinding(DefaultParameterSetName = 'List', SupportsShouldProcess, PositionalBinding = $false)]
param(
    [Parameter(ParameterSetName = 'List')]
    [ValidateSet('open', 'closed', 'all')]
    [string]$State = 'open',

    [Parameter(ParameterSetName = 'View', Mandatory)]
    [ValidateRange(1, 2147483647)]
    [int]$Number,

    [Parameter(ParameterSetName = 'Create')]
    [switch]$Create,
    [Parameter(ParameterSetName = 'Create')]
    [string]$Title,
    [Parameter(ParameterSetName = 'Create')]
    [string]$Body
)

$ErrorActionPreference = 'Stop'
if ($PSCmdlet.ParameterSetName -eq 'Create' -and (!$Create -or !$Title.Trim() -or !$Body.Trim())) {
    throw 'Creating an issue requires -Create, -Title and -Body.'
}

$repo = 'Luxo-Games/LuXoGit'
if ((git remote get-url origin) -notmatch '^(https://github\.com/|git@github\.com:)Luxo-Games/LuXoGit(\.git)?/?$') {
    throw "Run from a checkout of $repo."
}

# Keep the token in memory and send it only to the fixed API host.
$accounts = @(git credential-manager github list)
if ($LASTEXITCODE -ne 0 -or $accounts.Count -ne 1) {
    throw 'Use the GitHub connector or gh with the intended account.'
}
$previous = $env:GCM_INTERACTIVE
try {
    $env:GCM_INTERACTIVE = 'never'
    $credential = "protocol=https`nhost=github.com`nusername=$($accounts[0])`n`n" | git credential-manager get
} finally {
    $env:GCM_INTERACTIVE = $previous
}
$password = $credential | Where-Object { $_.StartsWith('password=') }
if ($LASTEXITCODE -ne 0 -or !$password) { throw 'GitHub sign-in unavailable.' }
$api = @{
    Authentication = 'Bearer'
    Token = ConvertTo-SecureString $password.Substring(9) -AsPlainText -Force
    MaximumRedirection = 0
    TimeoutSec = 30
    Headers = @{ Accept = 'application/vnd.github+json' }
}
$base = "https://api.github.com/repos/$repo/issues"

function Get-IssuePages([string]$Path) {
    for ($page = 1; ; $page++) {
        $items = Invoke-RestMethod @api -Uri "${base}${Path}&per_page=100&page=$page"
        if ($items -isnot [array]) { throw 'Expected a GitHub result page.' }
        $items | Where-Object { !$_.pull_request }
        if ($items.Count -lt 100) { break }
    }
}

$fields = 'number', 'state', 'state_reason', 'title', 'body', 'html_url', 'comments'
if ($Number) {
    $issue = Invoke-RestMethod @api -Uri "$base/$Number"
    if ($issue.pull_request) { throw "#$Number is a pull request." }
    $result = $issue | Select-Object $fields
    $result.comments = @(Get-IssuePages "/$Number/comments?sort=created" | Select-Object body, html_url)
} elseif ($Create) {
    $match = Get-IssuePages '?state=all' | Where-Object { $_.title.Trim() -eq $Title.Trim() }
    if ($match) { throw "Title already tracked at $($match.html_url -join ', ')" }
    if (!$PSCmdlet.ShouldProcess($repo, "Create issue '$Title'")) { return }
    $payload = @{ title = $Title.Trim(); body = $Body } | ConvertTo-Json
    $result = Invoke-RestMethod @api -Uri $base -Method Post -ContentType 'application/json; charset=utf-8' -Body $payload |
        Select-Object $fields
} else {
    $result = @(Get-IssuePages "?state=$State" | Select-Object $fields)
}
ConvertTo-Json -InputObject $result -Depth 4
