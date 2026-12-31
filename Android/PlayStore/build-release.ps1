[CmdletBinding()]
param(
    [switch]$RequireSigning
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$gradleWrapper = Join-Path $projectRoot "gradlew.bat"

if (-not (Test-Path -LiteralPath $gradleWrapper -PathType Leaf)) {
    throw "Gradle wrapper not found: $gradleWrapper"
}

$javaExecutable = $null
if (-not [string]::IsNullOrWhiteSpace($env:JAVA_HOME)) {
    $candidate = Join-Path $env:JAVA_HOME "bin\java.exe"
    if (Test-Path -LiteralPath $candidate -PathType Leaf) {
        $javaExecutable = $candidate
    }
}
if (-not $javaExecutable) {
    $javaCommand = Get-Command java.exe -ErrorAction SilentlyContinue
    if ($javaCommand) {
        $javaExecutable = $javaCommand.Source
    }
}
if (-not $javaExecutable) {
    throw "Java was not found. Set JAVA_HOME to a supported JDK 17 or 21 installation."
}

$javaVersion = (& $javaExecutable --version 2>&1 | Out-String)
if ($LASTEXITCODE -ne 0 -or $javaVersion -notmatch "(?m)\b(17|21)(?:\.|\s|$)") {
    throw "A supported JDK 17 or 21 is required. The selected Java runtime did not report either version."
}
$javaMajor = $Matches[1]
Write-Host "Java runtime: JDK $javaMajor ($javaExecutable)"

function Read-PropertyValue {
    param(
        [string]$Path,
        [string]$Name
    )

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        return $null
    }

    $escapedName = [regex]::Escape($Name)
    foreach ($line in Get-Content -LiteralPath $Path) {
        if ($line -match "^\s*$escapedName\s*=(.*)$") {
            return $Matches[1].Trim()
        }
    }
    return $null
}

function Resolve-Setting {
    param(
        [string]$EnvironmentName,
        [string]$PropertyName,
        [string]$KeystorePropertiesPath,
        [string]$LocalPropertiesPath
    )

    $environmentValue = [Environment]::GetEnvironmentVariable($EnvironmentName)
    if (-not [string]::IsNullOrWhiteSpace($environmentValue)) {
        return $environmentValue.Trim()
    }

    $keystoreValue = Read-PropertyValue -Path $KeystorePropertiesPath -Name $PropertyName
    if (-not [string]::IsNullOrWhiteSpace($keystoreValue)) {
        return $keystoreValue
    }

    return Read-PropertyValue -Path $LocalPropertiesPath -Name $PropertyName
}

$keystoreProperties = Join-Path $projectRoot "keystore.properties"
$localProperties = Join-Path $projectRoot "local.properties"
$storeFile = Resolve-Setting "IMD_PLAYSTORE_KEYSTORE_PATH" "storeFile" $keystoreProperties $localProperties
$storePassword = Resolve-Setting "IMD_PLAYSTORE_KEYSTORE_PASSWORD" "storePassword" $keystoreProperties $localProperties
$keyAlias = Resolve-Setting "IMD_PLAYSTORE_KEY_ALIAS" "keyAlias" $keystoreProperties $localProperties
$keyPassword = Resolve-Setting "IMD_PLAYSTORE_KEY_PASSWORD" "keyPassword" $keystoreProperties $localProperties

$resolvedStoreFile = $null
if (-not [string]::IsNullOrWhiteSpace($storeFile)) {
    if ([System.IO.Path]::IsPathRooted($storeFile)) {
        $resolvedStoreFile = $storeFile
    } else {
        $resolvedStoreFile = Join-Path (Join-Path $projectRoot "app") $storeFile
    }
}

$signingConfigured =
    -not [string]::IsNullOrWhiteSpace($resolvedStoreFile) -and
    -not [string]::IsNullOrWhiteSpace($storePassword) -and
    -not [string]::IsNullOrWhiteSpace($keyAlias) -and
    -not [string]::IsNullOrWhiteSpace($keyPassword) -and
    (Test-Path -LiteralPath $resolvedStoreFile -PathType Leaf)

if ($RequireSigning -and -not $signingConfigured) {
    throw "Signing was required, but a complete local keystore configuration was not found. Create your own upload key and configure keystore.properties; no signing values were printed."
}
if ($signingConfigured) {
    Write-Host "Release signing configuration: present (credential values hidden)"
} else {
    Write-Warning "Release signing configuration is absent or incomplete. Gradle will create unsigned release artifacts."
}

Write-Host "Building release AAB and APK..."
& $gradleWrapper bundleRelease assembleRelease
if ($LASTEXITCODE -ne 0) {
    throw "Gradle release build failed with exit code $LASTEXITCODE."
}

$aabPath = Join-Path $projectRoot "app\build\outputs\bundle\release\app-release.aab"
$apkDirectory = Join-Path $projectRoot "app\build\outputs\apk\release"
$apkFile = Get-ChildItem -LiteralPath $apkDirectory -Filter "*.apk" -File -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1

if (-not (Test-Path -LiteralPath $aabPath -PathType Leaf)) {
    throw "Release AAB was not created at $aabPath"
}
if (-not $apkFile) {
    throw "No release APK was created in $apkDirectory"
}
$apkPath = $apkFile.FullName

$sdkRoot = $env:ANDROID_HOME
if ([string]::IsNullOrWhiteSpace($sdkRoot)) {
    $sdkRoot = $env:ANDROID_SDK_ROOT
}
if ([string]::IsNullOrWhiteSpace($sdkRoot)) {
    throw "ANDROID_HOME or ANDROID_SDK_ROOT must point to the Android SDK."
}

$buildToolsRoot = Join-Path $sdkRoot "build-tools"
$buildTools = Get-ChildItem -LiteralPath $buildToolsRoot -Directory |
    Sort-Object { [version]$_.Name } -Descending |
    Select-Object -First 1
if (-not $buildTools) {
    throw "Android SDK Build Tools were not found under $buildToolsRoot"
}

$apksigner = Join-Path $buildTools.FullName "apksigner.bat"
$zipalign = Join-Path $buildTools.FullName "zipalign.exe"
if (-not (Test-Path -LiteralPath $apksigner -PathType Leaf)) {
    throw "apksigner was not found under $($buildTools.FullName)"
}
if (-not (Test-Path -LiteralPath $zipalign -PathType Leaf)) {
    throw "zipalign was not found under $($buildTools.FullName)"
}

$previousErrorActionPreference = $ErrorActionPreference
$ErrorActionPreference = "Continue"
$apkSignatureOutput = (& $apksigner verify --verbose $apkPath 2>&1 | Out-String)
$apkSigned = $LASTEXITCODE -eq 0
$ErrorActionPreference = $previousErrorActionPreference
$jarsigner = Join-Path $env:JAVA_HOME "bin\jarsigner.exe"
if (-not (Test-Path -LiteralPath $jarsigner -PathType Leaf)) {
    $jarsigner = Join-Path (Split-Path -Parent $javaExecutable) "jarsigner.exe"
}
$aabSignatureOutput = (& $jarsigner -verify $aabPath 2>&1 | Out-String)
$aabSigned = $aabSignatureOutput -match "(?im)^\s*jar verified\."

if ($apkSigned -and $aabSigned) {
    $signingStatus = "SIGNED"
} elseif (-not $apkSigned -and -not $aabSigned) {
    $signingStatus = "UNSIGNED"
} else {
    $signingStatus = "SIGNATURE CHECK MISMATCH"
}
Write-Host "Release artifact signing: $signingStatus"

if ($RequireSigning -and $signingStatus -ne "SIGNED") {
    throw "Signing was required, but both release artifacts did not verify as signed."
}

& $zipalign -c -P 16 4 $apkPath
if ($LASTEXITCODE -ne 0) {
    throw "The release APK did not pass the 16 KB zip alignment check."
}

$checksumPath = Join-Path $projectRoot "app\build\outputs\release-artifacts.sha256"
$checksumLines = @(
    (Get-FileHash -LiteralPath $aabPath -Algorithm SHA256).Hash.ToLowerInvariant() + "  " + [System.IO.Path]::GetFileName($aabPath)
    (Get-FileHash -LiteralPath $apkPath -Algorithm SHA256).Hash.ToLowerInvariant() + "  " + [System.IO.Path]::GetFileName($apkPath)
)
Set-Content -LiteralPath $checksumPath -Value $checksumLines -Encoding ascii

Write-Host ""
Write-Host "AAB: $aabPath"
Write-Host "APK: $apkPath"
Write-Host "SHA-256: $checksumPath"
Write-Host "Signing: $signingStatus"
