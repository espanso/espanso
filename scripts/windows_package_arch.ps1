# Shared Windows packaging helpers.
# Detects the PE machine type of a built espanso.exe so the same scripts can
# package x86_64 (native or cross) and aarch64 (native or cross) artifacts.

function Get-PeMachineArch {
    param(
        [Parameter(Mandatory = $true)]
        [string]$ExePath
    )

    if (-not (Test-Path -Path $ExePath -PathType Leaf)) {
        throw "Executable not found: $ExePath"
    }

    $stream = [System.IO.File]::OpenRead((Resolve-Path $ExePath))
    try {
        $reader = New-Object System.IO.BinaryReader($stream)
        $stream.Seek(0x3C, [System.IO.SeekOrigin]::Begin) | Out-Null
        $peOffset = $reader.ReadInt32()
        $stream.Seek($peOffset, [System.IO.SeekOrigin]::Begin) | Out-Null
        $signature = $reader.ReadUInt32()
        if ($signature -ne 0x00004550) {
            throw "Not a PE file: $ExePath"
        }
        $machine = $reader.ReadUInt16()
    }
    finally {
        $stream.Dispose()
    }

    switch ($machine) {
        0x8664 {
            # IMAGE_FILE_MACHINE_AMD64
            [pscustomobject]@{
                Name          = 'x86_64'
                CrtDir        = 'x64'
                InnoAllowed   = 'x64compatible'
                InnoInstall64 = 'x64compatible'
            }
        }
        0xAA64 {
            # IMAGE_FILE_MACHINE_ARM64
            [pscustomobject]@{
                Name          = 'aarch64'
                CrtDir        = 'arm64'
                InnoAllowed   = 'arm64'
                InnoInstall64 = 'arm64'
            }
        }
        default {
            throw "Unsupported PE machine type 0x$($machine.ToString('X4')) in $ExePath"
        }
    }
}
