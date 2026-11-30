$ErrorActionPreference = 'Continue'
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:CARGO_BUILD_JOBS = '4'

# All packages are optional. run-native.py checks actual executables.
$packages = @(
  'googlechrome', 'googlechromebeta', 'googlechromedev', 'chromium',
  'brave', 'vivaldi', 'opera', 'firefox', 'librewolf', 'zen-browser'
)
foreach ($package in $packages) {
  choco install $package --yes --no-progress --limit-output
  if ($LASTEXITCODE -eq 0) {
    Write-Host "installed: $package"
  } else {
    Write-Host "unavailable: $package"
  }
}
Write-Host 'Microsoft Edge is preinstalled on windows-latest.'
# Package failures are reported above and checked as runtime skips by the
# scenario runner. Do not propagate the last optional choco exit code.
exit 0
