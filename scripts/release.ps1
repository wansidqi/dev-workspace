# Builds the optimised app and archives it under releases/<branch>/, where
# <branch> is the current git branch with unsafe characters replaced by '-'
# (e.g. feature/http-backend -> releases/feature-http-backend/). Rebuilding a
# branch replaces that branch's folder, so there is one build per branch.
#
# Usage (from the repository root):
#   powershell -File scripts\release.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$branch = (git rev-parse --abbrev-ref HEAD).Trim()
if (-not $branch -or $branch -eq 'HEAD') { throw 'could not determine the current git branch' }
# Keep the branch name safe as a folder name: lowercase, letters, digits, hyphens.
$folder = ($branch.ToLower() -replace '[^a-z0-9]+', '-').Trim('-')
if (-not $folder) { throw "branch name '$branch' has no usable characters for a folder name" }

cargo build --release -p app
if ($LASTEXITCODE -ne 0) { throw 'cargo build --release failed' }

$exe = Join-Path $root 'target\release\devspace.exe'
if (-not (Test-Path $exe)) { throw "missing $exe" }

$dir = Join-Path $root "releases\$folder"
if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
New-Item -ItemType Directory -Path $dir | Out-Null
Copy-Item $exe $dir

$commit = (git rev-parse --short HEAD).Trim()
$dirty = if (git status --porcelain) { ' (uncommitted changes)' } else { '' }
"devspace build $folder`nbranch $branch`ncommit $commit$dirty" | Set-Content (Join-Path $dir 'BUILD.txt') -Encoding utf8

Write-Host "Release saved to $dir"
