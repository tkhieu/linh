$ErrorActionPreference = 'Continue'
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:CARGO_BUILD_JOBS = '4'

# All packages are optional. run-native.py checks actual executables.
$packages = @(
  'googlechrome', 'googlechromebeta', 'googlechromedev', 'chromium',
  'brave', 'vivaldi', 'opera', 'firefox', 'librewolf', 'zen-browser', 'yandexbrowser'
)
$wingetFallbacks = @{
  'googlechromebeta' = 'Google.Chrome.Beta'
  'googlechromedev' = 'Google.Chrome.Dev'
  'zen-browser' = 'Zen-Team.Zen-Browser'
  'yandexbrowser' = 'Yandex.Browser'
}
$statuses = @{}
foreach ($package in $packages) {
  choco install $package --yes --no-progress --limit-output
  $chocoExit = $LASTEXITCODE
  $installed = $chocoExit -eq 0
  $wingetExit = $null
  if (-not $installed -and $wingetFallbacks.ContainsKey($package)) {
    $wingetId = $wingetFallbacks[$package]
    if (Get-Command winget -ErrorAction SilentlyContinue) {
      winget install --id $wingetId --exact --source winget --silent --disable-interactivity --accept-package-agreements --accept-source-agreements
      $wingetExit = $LASTEXITCODE
      $installed = $wingetExit -eq 0
    } else {
      Write-Host "WinGet unavailable for $wingetId"
    }
  }
  $statuses[$package] = @{ installed = $installed; chocoExit = $chocoExit; wingetExit = $wingetExit }
  Write-Host "$(if ($installed) { 'installed' } else { 'unavailable' }): $package (choco=$chocoExit winget=$wingetExit)"
}
$statuses | ConvertTo-Json -Depth 3 | Set-Content (Join-Path $env:RUNNER_TEMP 'linh-browser-installs.json') -Encoding utf8
Write-Host 'Microsoft Edge is preinstalled on windows-latest.'
# Package failures are reported above and checked as runtime skips by the
# scenario runner. Do not propagate the last optional choco exit code.
exit 0
