#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('\A[0-9]+\.[0-9]+\.[0-9]+\z')]
    [string] $Version,

    [Parameter(Mandatory)]
    [string] $Binary,

    [Parameter(Mandatory)]
    [string] $OutputDir
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) {
    throw 'Windows is required to run the Inno Setup compiler.'
}

$binaryPath = (Resolve-Path -LiteralPath $Binary).ProviderPath
$stream = [IO.File]::OpenRead($binaryPath)
try {
    $reader = [IO.BinaryReader]::new($stream)
    if ($stream.Length -lt 64 -or $reader.ReadUInt16() -ne 0x5A4D) {
        throw "Not a Windows executable: $binaryPath"
    }
    $stream.Position = 0x3C
    $headerOffset = $reader.ReadUInt32()
    if ($headerOffset -gt $stream.Length - 6) {
        throw "Invalid PE header: $binaryPath"
    }
    $stream.Position = $headerOffset
    if ($reader.ReadUInt32() -ne 0x00004550 -or $reader.ReadUInt16() -ne 0x8664) {
        throw "Expected an x86_64 Windows executable: $binaryPath"
    }
} finally {
    $stream.Dispose()
}

$innoVersion = '7.1.1'
$innoTag = 'is-' + $innoVersion.Replace('.', '_')
$bootstrapName = "innosetup-$innoVersion-x64.exe"
$bootstrapHash = '8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0'
$tools = Join-Path $PSScriptRoot '../../target/packaging-tools' -Resolve:$false
$tools = [IO.Path]::GetFullPath($tools)
$compilerDir = Join-Path $tools "inno-$innoVersion-x64"
$iscc = Join-Path $compilerDir 'ISCC.exe'
if (-not [IO.File]::Exists($iscc)) {
    $null = [IO.Directory]::CreateDirectory($tools)
    $bootstrap = Join-Path $tools $bootstrapName
    if (-not [IO.File]::Exists($bootstrap)) {
        $download = "$bootstrap.$([guid]::NewGuid().ToString('N')).tmp"
        try {
            Invoke-WebRequest -Uri "https://github.com/jrsoftware/issrc/releases/download/$innoTag/$bootstrapName" -OutFile $download
            if ((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $bootstrapHash) {
                throw "Unexpected SHA-256 for $bootstrapName."
            }
            Move-Item -LiteralPath $download -Destination $bootstrap -Force
        } finally {
            if ([IO.File]::Exists($download)) { [IO.File]::Delete($download) }
        }
    } elseif ((Get-FileHash -LiteralPath $bootstrap -Algorithm SHA256).Hash -ne $bootstrapHash) {
        throw "Unexpected SHA-256 for $bootstrap. Remove it and rerun packaging."
    }

    $staging = "$compilerDir.$([guid]::NewGuid().ToString('N')).tmp"
    try {
        # Portable mode omits the uninstaller, shortcuts, and file associations.
        $process = Start-Process -FilePath $bootstrap -Wait -PassThru -ArgumentList @(
            '/PORTABLE=1', '/CURRENTUSER', '/VERYSILENT', '/SUPPRESSMSGBOXES',
            '/NORESTART', '/SP-', '/NOICONS', '/TASKS=', "/DIR=`"$staging`""
        )
        if ($process.ExitCode -ne 0 -or -not [IO.File]::Exists((Join-Path $staging 'ISCC.exe'))) {
            throw "Portable Inno Setup bootstrap failed (exit code $($process.ExitCode))."
        }
        [IO.Directory]::Move($staging, $compilerDir)
    } finally {
        if ([IO.Directory]::Exists($staging)) { [IO.Directory]::Delete($staging, $true) }
    }
}

$outputPath = [IO.Path]::GetFullPath($OutputDir, (Get-Location).ProviderPath)
$null = [IO.Directory]::CreateDirectory($outputPath)
& $iscc '--no-ide-signtools' "--define=AppVersion=$Version" "--define=AppBinary=$binaryPath" "--output-dir=$outputPath" (Join-Path $PSScriptRoot 'setup.iss')
if ($LASTEXITCODE -ne 0) {
    throw "Inno Setup compilation failed (exit code $LASTEXITCODE)."
}

$portablePath = Join-Path $outputPath "vgn-tools-$Version-windows-x86_64.exe"
if (-not [string]::Equals($binaryPath, $portablePath, [StringComparison]::OrdinalIgnoreCase)) {
    [IO.File]::Copy($binaryPath, $portablePath, $true)
}

$zipPath = Join-Path $outputPath "vgn-tools-$Version-windows-x86_64-portable.zip"
[IO.File]::Delete($zipPath)
$zip = [IO.Compression.ZipFile]::Open($zipPath, [IO.Compression.ZipArchiveMode]::Create)
try {
    $null = $zip.CreateEntry('data/')
    $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $portablePath, 'vgn-tools.exe')
    $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $PSScriptRoot '../README.txt'), 'README.txt')
    $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $PSScriptRoot '../../LICENSE'), 'LICENSE')
} finally {
    $zip.Dispose()
}
