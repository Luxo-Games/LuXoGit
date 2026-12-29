#Requires -Version 7.0
[CmdletBinding(DefaultParameterSetName = 'List', SupportsShouldProcess, PositionalBinding = $false)]
param(
    [Parameter(ParameterSetName = 'List')]
    [ValidateSet('open', 'closed', 'all')]
    [string]$State = 'open',

    [Parameter(ParameterSetName = 'View', Mandatory)]
    [Parameter(ParameterSetName = 'Claim', Mandatory)]
    [Parameter(ParameterSetName = 'Comment', Mandatory)]
    [Parameter(ParameterSetName = 'Update', Mandatory)]
    [ValidateRange(1, 2147483647)]
    [int]$Number,

    [Parameter(ParameterSetName = 'Claim', Mandatory)]
    [switch]$Claim,

    [Parameter(ParameterSetName = 'Comment', Mandatory)]
    [ValidatePattern('\S')]
    [string]$Comment,

    [Parameter(ParameterSetName = 'Update', Mandatory)]
    [AllowEmptyString()]
    [string]$ExpectedBody,
    [Parameter(ParameterSetName = 'Update')]
    [switch]$Complete,

    [Parameter(ParameterSetName = 'Create')]
    [switch]$Create,
    [Parameter(ParameterSetName = 'Create')]
    [string]$Title,
    [Parameter(ParameterSetName = 'Create')]
    [Parameter(ParameterSetName = 'Update', Mandatory)]
    [ValidatePattern('\S')]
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

$fields = 'number', 'state', 'state_reason', 'title', 'body', 'html_url', 'comments',
    @{ Name = 'assignees'; Expression = { ,@($_.assignees | ForEach-Object login) } }
if ($Number) {
    if ($Claim) {
        $login = (Invoke-RestMethod @api -Uri 'https://api.github.com/user').login
        if (!$login) { throw 'Could not identify the signed-in GitHub account.' }
    }
    $issue = Invoke-RestMethod @api -Uri "$base/$Number"
    if ($issue.pull_request) { throw "#$Number is a pull request." }
    if ($Claim) {
        if ($issue.state -ne 'open') { throw "#$Number is no longer open." }
        if ($issue.assignees -isnot [array]) { throw "Could not read the assignees for #$Number." }
        if ($issue.assignees.Count) {
            throw "#$Number is already assigned to $($issue.assignees.login -join ', '). Check for ongoing work before proceeding."
        }
        if (!$PSCmdlet.ShouldProcess("$repo#$Number", "Assign issue to @$login")) { return }
        # Add without replacing anyone who claimed the issue since the last read.
        $payload = @{ assignees = @($login) } | ConvertTo-Json
        $null = Invoke-RestMethod @api -Uri "$base/$Number/assignees" -Method Post -ContentType 'application/json; charset=utf-8' -Body $payload
        $issue = Invoke-RestMethod @api -Uri "$base/$Number"
        if ($issue.state -ne 'open' -or $issue.assignees.Count -ne 1 -or $issue.assignees[0].login -ne $login) {
            throw "Could not verify an exclusive claim on #$Number for @$login. Check GitHub for competing work."
        }
    }
    if ($PSCmdlet.ParameterSetName -eq 'Update') {
        if ($issue.state -ne 'open') { throw "#$Number is no longer open." }
        if (![string]::Equals([string]$issue.body, $ExpectedBody, [StringComparison]::Ordinal)) {
            throw "Issue #$Number changed. Review the current body before updating."
        }
        $patch = @{ body = $Body }
        $action = 'Update issue body'
        if ($Complete) {
            $patch.state = 'closed'
            $patch.state_reason = 'completed'
            $action = 'Update issue body and close as completed'
        }
        if ($Complete -or $Body -cne $ExpectedBody) {
            if (!$PSCmdlet.ShouldProcess("$repo#$Number", $action)) { return }
            $payload = $patch | ConvertTo-Json
            $null = Invoke-RestMethod @api -Uri "$base/$Number" -Method Patch -ContentType 'application/json; charset=utf-8' -Body $payload
            $issue = Invoke-RestMethod @api -Uri "$base/$Number"
            $expectedState = if ($Complete) { 'closed' } else { 'open' }
            if ($issue.body -cne $Body -or $issue.state -ne $expectedState -or ($Complete -and $issue.state_reason -ne 'completed')) {
                throw "Could not verify the update to #$Number. Read it again before retrying."
            }
        }
    }
    $result = $issue | Select-Object $fields
    $result.comments = @(Get-IssuePages "/$Number/comments?sort=created" | Select-Object body, html_url)
    if ($PSCmdlet.ParameterSetName -eq 'Comment' -and $result.comments.body -cnotcontains $Comment) {
        if (!$PSCmdlet.ShouldProcess("$repo#$Number", 'Post issue comment')) { return }
        $payload = @{ body = $Comment } | ConvertTo-Json
        $posted = Invoke-RestMethod @api -Uri "$base/$Number/comments" -Method Post -ContentType 'application/json; charset=utf-8' -Body $payload
        $result.comments = @(Get-IssuePages "/$Number/comments?sort=created" | Select-Object body, html_url)
        if (!($result.comments | Where-Object { $_.html_url -eq $posted.html_url -and $_.body -ceq $Comment })) {
            throw "Could not verify the comment on #$Number. Read it again before retrying."
        }
    }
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
