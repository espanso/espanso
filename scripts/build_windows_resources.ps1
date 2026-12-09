#!/usr/bin/env pwsh

# Stop on any error
$ErrorActionPreference = "Stop"

# Enable verbose output
# Set-PSDebug -Strict -Trace 1

$TARGET_DIR = "target/windows/resources"

. "$PSScriptRoot\windows_package_arch.ps1"

function Main {
    if ([string]::IsNullOrEmpty($env:EXEC_PATH)) {
        Write-Output "EXEC_PATH is a required environment variable for this script`n"
        Write-Output 'Please do $env:EXEC_PATH = ".\target\release\espanso.exe" for release'
        Write-Output 'or $env:EXEC_PATH = ".\target\debug\espanso.exe" for debug mode'
    }

    $EXEC_PATH = Test-Path -Path $env:EXEC_PATH
    if (!$EXEC_PATH) {
        Write-Error "Could not find executable $env:EXEC_PATH`n"
    }

    $arch = Get-PeMachineArch $env:EXEC_PATH
    $crtDirMatch = "*\$($arch.CrtDir)\*"
    Write-Output "Packaging $($arch.Name) executable; bundling VC redist from $($arch.CrtDir)"

    # Locate the desktop VC redist directory from vcruntime140.dll (both x64 and
    # ARM64 link this). Build Tools installs under Program Files (x86).
    # Skip the OneCore and debug redistributables so the desktop CRT is bundled.
    $vsRoots = @(
        "C:\Program Files\Microsoft Visual Studio",
        "C:\Program Files (x86)\Microsoft Visual Studio"
    ) | Where-Object { Test-Path $_ }
    $vcruntime_dll = Get-ChildItem -Path $vsRoots -Recurse -Filter "vcruntime140.dll" -ErrorAction SilentlyContinue |
        Where-Object {
            $_.FullName -like "*\VC\Redist\MSVC\*" -and
            $_.FullName -like $crtDirMatch -and
            $_.FullName -notlike "*\onecore\*" -and
            $_.FullName -notlike "*\debug_nonredist\*"
        } |
        Select-Object -First 1 -ExpandProperty FullName

    # Fail if it doesn't exists
    if (-not $vcruntime_dll) {
        Write-Error "Could not find vcruntime140.dll for $($arch.CrtDir)"
    }

    # Clean the output directory
    if (Test-Path $TARGET_DIR) {
        Remove-Item $TARGET_DIR -Recurse -Force
    }

    Write-Output "Building windows resources..."
    New-Item -Path $TARGET_DIR -ItemType Directory -Force | Out-Null

    $tooldir = Split-Path $vcruntime_dll -Parent

    Get-ChildItem -Path $tooldir -Filter "*.dll" | Copy-Item -Destination $TARGET_DIR

    # Keep only redistributable DLLs that match the executable architecture.
    # The ARM64 VC redist folder currently ships an x64 vcruntime140_1.dll;
    # ARM64 espanso links vcruntime140.dll and does not load vcruntime140_1.dll.
    Get-ChildItem -Path $TARGET_DIR -Filter "*.dll" | ForEach-Object {
        $dllArch = Get-PeMachineArch $_.FullName
        if ($dllArch.Name -ne $arch.Name) {
            Write-Output "Skipping $($dllArch.Name) DLL $($_.Name) (executable is $($arch.Name))"
            Remove-Item $_.FullName -Force
        }
    }

    Copy-Item -Path $env:EXEC_PATH -Destination "$TARGET_DIR/espansod.exe"

    # Create the command helper script
    $commandContent = '@"%~dp0espansod.exe" %*'
    $commandContent | Out-File "$TARGET_DIR/espanso.cmd" -Encoding ASCII

    Write-Output "Build Windows Resources Done!"
}

Main @PSBoundParameters
