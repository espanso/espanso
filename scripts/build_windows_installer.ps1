#!/usr/bin/env pwsh

# Stop on any error
$ErrorActionPreference = "Stop"

# Enable verbose output
# Set-PSDebug -Strict -Trace 1

# Define constants
$INSTALLER_NAME = "Espanso-Win-Installer"
$RESOURCE_DIR = "target/windows/resources"

. "$PSScriptRoot\windows_package_arch.ps1"

$BASE_DIR = Get-Location

$ResourcesDirExists = Test-Path -Path $RESOURCE_DIR
if (!$ResourcesDirExists) {
    Write-Error "You need to build the windows resources first.`nPlease run scripts/build_windows_resources.ps1"
    exit 1
}

if (Get-Command iscc -errorAction SilentlyContinue) {
    "iscc installed!"
}
else {
    Write-Error "Iscc is not installed. Please visit the website or choco-install it"
    exit 1
}

function Get-TomlVersion {
    $TomlPath = Join-Path $BASE_DIR "espanso/Cargo.toml"

    if (-not (Get-Module -ListAvailable -Name 'PSTOML')) {
        Install-Module -Name 'PSTOML' -Force
    }
    Import-Module 'PSTOML'

    $tomlContent = Get-Content -Path $TomlPath -Raw | ConvertFrom-Toml
    if ($tomlContent.package -and $tomlContent.package.version) {
        return $tomlContent.package.version
    }

    Write-Error "Could not find the version in Cargo.toml"
}

function Main {
    $espansod_path = Join-Path $BASE_DIR "target\windows\resources\espansod.exe"
    $packageArch = Get-PeMachineArch $espansod_path
    $archName = $packageArch.Name
    Write-Output "Building installer for $archName"

    $script_resources_path = Join-Path $BASE_DIR "scripts/resources/windows"
    $template_path = Join-Path $script_resources_path "setupscript.iss"

    try {
        $template = Get-Content $template_path -Raw
    }
    catch {
        Write-Error "Failed to read template file: '$template_path' - $($PSItem.Exception.Message)"
    }

    $version = Get-TomlVersion
    $homepage = "https://espanso.org/"

    $license = Join-Path $BASE_DIR "LICENSE"
    $icon = Join-Path $script_resources_path "icon.ico"
    $cli_helper = Join-Path $script_resources_path "espanso.cmd"
    $output_dir = Join-Path $BASE_DIR "target/windows"

    $include_paths = ""
    Get-ChildItem -Path $RESOURCE_DIR -Filter "*.dll" | ForEach-Object {
        $winpath_dll = $PSItem.FullName
        $include_paths += "Source: `"$winpath_dll`"; DestDir: `"{app}`"; Flags: ignoreversion`r`n"
    }

    # Use String.Replace: placeholders contain `{`, and PowerShell -replace is regex.
    $template = $template.Replace('{{{app_version}}}', $version)
    $template = $template.Replace('{{{app_url}}}', $homepage)
    $template = $template.Replace('{{{app_license}}}', $license)
    $template = $template.Replace('{{{app_icon}}}', $icon)
    $template = $template.Replace('{{{cli_helper}}}', $cli_helper)
    $template = $template.Replace('{{{output_dir}}}', $output_dir)
    $template = $template.Replace('{{{output_name}}}', "$INSTALLER_NAME-$archName")
    $template = $template.Replace('{{{architectures_allowed}}}', $packageArch.InnoAllowed)
    $template = $template.Replace('{{{architectures_install_64}}}', $packageArch.InnoInstall64)
    $template = $template.Replace('{{{executable_path}}}', $espansod_path)
    $template = $template.Replace('{{{dll_include}}}', $include_paths)

    $iss_setup = Join-Path $RESOURCE_DIR "setupscript.iss"
    $template | Out-File $iss_setup -Encoding UTF8

    # Helpful for debugging in CI, as the iscc errors mention line numbers
    Get-Content $iss_setup | ForEach-Object { $i = 1 } { "$i`t$PSItem"; $i++ }

    # Execute the Inno Setup Compiler
    iscc "$iss_setup"

    Write-Output "Windows Installer Done!"
}

Main @PSBoundParameters
