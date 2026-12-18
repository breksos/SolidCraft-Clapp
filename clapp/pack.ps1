# Builds SolidCraft for Windows and packs it as a clapp: clapp/out/com.breksos.solidcraft-windows-x64.clapp.
param(
    # The cargo profile to build and take the programs from.
    [string]$CargoProfile = 'release',
    # How many crates cargo builds at once; 0 leaves it to cargo.
    [int]$Jobs = 0,
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (-not $SkipBuild) {
    # The app's default features without usage-stats: a fork's copy sends nothing to the SolidCraft project.
    $features = ('raytrace-cpu', 'bundled-render-library', 'profile', 'mesh-convert', 'cadir', 'solidcore' |
            ForEach-Object { "solidcraft/$_" }) -join ','
    $cargo = @('build', '--locked', '--profile', $CargoProfile, '-p', 'solidcraft', '-p', 'solidcraft-agent', '--no-default-features', '--features', $features)
    if ($Jobs -gt 0) { $cargo += @('-j', "$Jobs") }
    Push-Location $root
    try { cargo @cargo } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
}
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$built = Join-Path $target $CargoProfile

# The folder that becomes the package: only what is listed here goes in.
$pkg = Join-Path $PSScriptRoot 'pkg'
if (Test-Path $pkg) { Remove-Item $pkg -Recurse -Force }
foreach ($dir in 'bin', 'assets', 'licenses') { [void](New-Item -ItemType Directory -Force (Join-Path $pkg $dir)) }
Copy-Item (Join-Path $PSScriptRoot 'clatch.json') $pkg
Copy-Item (Join-Path $PSScriptRoot 'assets\*.png') (Join-Path $pkg 'assets')
Copy-Item (Join-Path $built 'solidcraft.exe'), (Join-Path $built 'solidcraft-agent.exe') (Join-Path $pkg 'bin')
Get-ChildItem $root -File | Where-Object { $_.Name -match '^(LICENSE|NOTICE|ATTRIBUTION\.md|THIRD)' } | Copy-Item -Destination (Join-Path $pkg 'licenses')

# What the launcher enforces at install, checked here so a CI run without the launcher still fails
# on a package it would refuse (clappkit docs/format.md sections 6-9, playbook 13).
$manifest = Get-Content (Join-Path $pkg 'clatch.json') -Raw | ConvertFrom-Json
function Assert-Safe([string]$what, [string]$path, [string]$pattern) {
    if ($path -notmatch $pattern) { throw "clatch.json $what '$path' is not an allowed path" }
}
Assert-Safe 'launch.windows' $manifest.launch.windows '^[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)*$'
Assert-Safe 'connector.cliBin' $manifest.connector.cliBin '^[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)*$'
foreach ($rel in $manifest.launch.windows, "$($manifest.connector.cliBin).exe", $manifest.icon, $manifest.banner) {
    if (-not (Test-Path (Join-Path $pkg $rel))) { throw "clatch.json names $rel, which the package lacks" }
}
Get-ChildItem $pkg -Recurse -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint } |
    ForEach-Object { throw "a .clapp ships real files only, not links: $($_.FullName)" }

$out = Join-Path $PSScriptRoot 'out'
[void](New-Item -ItemType Directory -Force $out)
$clatch = Get-Command clatch -ErrorAction SilentlyContinue
$clatch = if ($clatch) { $clatch.Source } else { Join-Path $env:LOCALAPPDATA 'Clatch\bin\clatch.exe' }
if (Test-Path $clatch) {
    & $clatch validate $pkg
    if ($LASTEXITCODE -ne 0) { throw 'the package does not meet the contract' }
    Push-Location $out
    try { & $clatch pack $pkg } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'packing failed' }
} else {
    # No launcher on this machine (a CI runner): a .clapp is a deflated zip rooted at clatch.json.
    $name = "$($manifest.id)-windows-x64.clapp"
    $file = Join-Path $out $name
    if (Test-Path $file) { Remove-Item $file -Force }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::Open($file, 'Create')
    try {
        $base = (Resolve-Path $pkg).Path.TrimEnd('\') + '\'
        Get-ChildItem $pkg -Recurse -File | ForEach-Object {
            $entry = $_.FullName.Substring($base.Length).Replace('\', '/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $entry, 'Optimal')
        }
    } finally { $zip.Dispose() }
}
Get-ChildItem $out -File | Select-Object Name, Length
