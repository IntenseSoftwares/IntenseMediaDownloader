[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)]
  [ValidateNotNullOrEmpty()]
  [string]$Path
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Release-ComObjectSafely {
  param([object]$ComObject)
  if ($null -ne $ComObject -and [System.Runtime.InteropServices.Marshal]::IsComObject($ComObject)) {
    [void][System.Runtime.InteropServices.Marshal]::FinalReleaseComObject($ComObject)
  }
}

$resolvedItems = @()
try {
  $resolvedItems = @(Resolve-Path -LiteralPath $Path -ErrorAction Stop)
} catch {
  [Console]::Error.WriteLine("MSI file not found or cannot be resolved: $Path")
  exit 1
}

if ($resolvedItems.Count -ne 1) {
  [Console]::Error.WriteLine("Expected a single MSI file path, resolved $($resolvedItems.Count) items for: $Path")
  exit 1
}

$fullPath = $resolvedItems[0].ProviderPath
if ([string]::IsNullOrWhiteSpace($fullPath) -or -not (Test-Path -LiteralPath $fullPath -PathType Leaf)) {
  [Console]::Error.WriteLine("MSI path must refer to an existing file: $fullPath")
  exit 1
}

$requiredProperties = @('ProductName', 'ProductVersion', 'Manufacturer', 'UpgradeCode')
$metadata = [ordered]@{}
$installer = $null
$database = $null

try {
  $installer = New-Object -ComObject WindowsInstaller.Installer
  # Open mode 0 = msiOpenDatabaseModeReadOnly.
  $database = $installer.OpenDatabase($fullPath, [int]0)

  foreach ($propertyName in $requiredProperties) {
    $view = $null
    $record = $null
    $viewOpened = $false
    try {
      $query = "SELECT ``Value`` FROM ``Property`` WHERE ``Property`` = '$propertyName'"
      $view = $database.OpenView($query)
      $view.Execute()
      $viewOpened = $true
      $record = $view.Fetch()
      if ($null -eq $record) {
        throw "MSI Property table is missing required property '$propertyName' in '$fullPath'."
      }
      $value = [string]$record.StringData(1)
      if ([string]::IsNullOrWhiteSpace($value)) {
        throw "MSI Property table has an empty value for required property '$propertyName' in '$fullPath'."
      }
      $metadata[$propertyName] = $value
    } finally {
      if ($null -ne $view -and $viewOpened) {
        try {
          $view.Close()
        } catch {
          [Console]::Error.WriteLine("Warning: failed to close MSI view for '$propertyName': $($_.Exception.Message)")
        }
      }
      Release-ComObjectSafely -ComObject $record
      Release-ComObjectSafely -ComObject $view
    }
  }

  # Optionally read ProductCode when present (used by CI ARP verification without breaking minimal test MSIs).
  $pcView = $null
  $pcRecord = $null
  $pcViewOpened = $false
  try {
    $pcView = $database.OpenView("SELECT ``Value`` FROM ``Property`` WHERE ``Property`` = 'ProductCode'")
    $pcView.Execute()
    $pcViewOpened = $true
    $pcRecord = $pcView.Fetch()
    if ($null -ne $pcRecord) {
      $pcValue = [string]$pcRecord.StringData(1)
      if (-not [string]::IsNullOrWhiteSpace($pcValue)) {
        $metadata['ProductCode'] = $pcValue.Trim()
      }
    }
  } catch {
    [Console]::Error.WriteLine("Note: optional ProductCode property could not be read: $($_.Exception.Message)")
  } finally {
    if ($null -ne $pcView -and $pcViewOpened) {
      try { $pcView.Close() } catch {}
    }
    Release-ComObjectSafely -ComObject $pcRecord
    Release-ComObjectSafely -ComObject $pcView
  }
} catch {
  [Console]::Error.WriteLine("Failed to read MSI metadata from '$fullPath': $($_.Exception.Message)")
  if ($null -ne $_.Exception.InnerException) {
    [Console]::Error.WriteLine("Inner exception: $($_.Exception.InnerException.Message)")
  }
  exit 1
} finally {
  Release-ComObjectSafely -ComObject $database
  Release-ComObjectSafely -ComObject $installer
}

[Console]::Out.WriteLine(([pscustomobject]$metadata | ConvertTo-Json -Compress))
