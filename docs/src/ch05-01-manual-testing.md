# Manual testing

It hurts a developer to say that an app needs manual testing, but in this case is
shorter to test the app manually instead of building lines upon lines just to
save a couple of minutes of inconvenience every 4 months.

As far as we can go with automated tests, we will, but for some cases like:

- Is it installable in current Debian stable? No problems with glibc?
- Does it work in a known-problematic app like a browser?
- Does anything seems off?

It's better a human to detect them, than CI. The last scenario we want to happen
is to reach users 😢.

## Getting the latest development version

Every push to `dev` that touches more than documentation is built by the
[Dev Release](https://github.com/espanso/espanso/actions/workflows/dev-release.yml?query=branch%3Adev)
workflow. You can download one of those builds, or compile it yourself.

The steps below are for Windows, and use portable mode so that your usual Espanso
and its configuration are left untouched. The same workflow also publishes Linux
and macOS artifacts. To compile on those platforms, see
[Building and compilation](./ch03-00-building-and-compilation.md).

> **Run only one copy of Espanso at a time.** Two copies could both expand the
> same trigger. Run `espanso stop` on your usual version before starting the
> development one.

### Option 1: Download a build

1. Sign in to GitHub, which is required to download artifacts.
2. Open the latest successful run of the
   [Dev Release](https://github.com/espanso/espanso/actions/workflows/dev-release.yml?query=branch%3Adev)
   workflow. Take note of its commit, you'll need it to report bugs.
3. Download `Windows Artifacts` (or `Windows ARM64 Artifacts`) and extract it.
   There are two ways to get to it, use whichever you prefer:
   - **From the Summary page:** scroll down to the **Artifacts** section and
     click the artifact name.
   - **Or, from the job:** in the job list on the left, click `windows` (or
     `windows-arm`), expand the **Upload artifacts** step, and click the
     **Artifact download URL** link at the end of its log.
4. Extract the `Espanso-Win-Portable-*.zip` file you'll find inside.
5. Double click on `START_ESPANSO.bat`.

### Option 2: Build it yourself

First, install the [prerequisites](./ch03-01-windows.md#prerequisites). Then run
this in PowerShell, from the root of the repository. Repeat it whenever you want
to update:

```powershell
$qa = "C:\Temp\espanso-dev"

# Update and build. If this fails, don't continue with the next steps
git switch dev && git pull --ff-only origin dev && cargo build --release -p espanso

# Gather the executable and the DLLs it needs
$env:EXEC_PATH = "target\release\espanso.exe"
scripts\build_windows_resources.ps1

# Stop the previous development version, if there is one
if (Test-Path "$qa\espanso.cmd") { & "$qa\espanso.cmd" stop }

# These two directories are what enables portable mode
New-Item -ItemType Directory -Force "$qa\.espanso", "$qa\.espanso-runtime"
Copy-Item target\windows\resources\* $qa -Force
git log -1 --format="%h %cd %s" > "$qa\COMMIT.txt"

Start-Process "$qa\espansod.exe" launcher
```

> `&&` needs PowerShell 7 or later. In Windows PowerShell 5.1, run those three
> commands one by one.

Don't test from `target\windows\espanso-portable`:
`scripts\build_windows_portable.ps1` deletes that directory each time it runs,
including any configuration inside it.

### Check that you are testing the right version

From the directory that contains the development version, run:

```powershell
Get-Process espansod | Select-Object Path # only the development version is running
.\espanso.cmd path                        # the paths are inside this directory
.\espanso.cmd log                         # there are no unexpected errors
```

To test with your own snippets, copy the contents of your usual configuration
directory (`espanso path` prints it) into `.espanso`.

When you report a bug, include the commit. The version number alone doesn't
identify a development build.

## Checklist we want to do for manual testing

Take this as a shopping-list, not exhaustive:

- [ ] `espanso` in installable
- [ ] `espanso start` effectively starts the GUI
- [ ] `:espanso` makes an expansion

In linux:
- [ ] `espanso service start` doesn't crash
- [ ] On KDE Wayland, ordinary typing reaches a
      focused app without stalling when no match is triggered. If
      `emulate_alt_codes` is enabled, an Alt-numpad sequence still expands.
- [ ] App-specific configs match active windows on KDE Wayland, wlroots
      compositors (including after a compositor restart), and GNOME Wayland
      (with the Focused Window D-Bus or Window Calls extension).
