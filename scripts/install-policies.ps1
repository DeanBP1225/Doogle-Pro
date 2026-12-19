# Copy Doogle Pro's flat Chromium policy file into HKCU for the current user.
# ShowHomeButton is always set, and other values already in the key are kept.
# No administrator account is required.

$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$candidates = @(
    (Join-Path $here "..\data\policies\doogle-pro-policy.json"),
    (Join-Path $env:APPDATA "DooglePro\policies\doogle-pro-policy.json")
)
$jsonPath = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $jsonPath) {
    Write-Error "Policy file not found. Start Doogle Pro once so it can write policies."
}
$policy = Get-Content -Raw -Path $jsonPath | ConvertFrom-Json
$key = "HKCU:\Software\Policies\Chromium"
New-Item -Path $key -Force | Out-Null
New-ItemProperty -Path $key -Name "ShowHomeButton" -Value 1 -PropertyType DWord -Force | Out-Null
foreach ($prop in $policy.PSObject.Properties) {
    $name = $prop.Name
    $value = $prop.Value
    if ($value -is [bool]) {
        $dword = if ($value) { 1 } else { 0 }
        New-ItemProperty -Path $key -Name $name -Value $dword -PropertyType DWord -Force | Out-Null
    } elseif ($value -is [int] -or $value -is [long]) {
        New-ItemProperty -Path $key -Name $name -Value ([int]$value) -PropertyType DWord -Force | Out-Null
    } else {
        New-ItemProperty -Path $key -Name $name -Value ([string]$value) -PropertyType String -Force | Out-Null
    }
}
Write-Output "Installed Doogle Pro policies for the current user from $jsonPath"
