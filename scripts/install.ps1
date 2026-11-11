<#
.SYNOPSIS
  Installs or updates Things for Windows for the current user, or uninstalls it.

.DESCRIPTION
  Builds the release exe, closes the running app, copies the exe to
  %LOCALAPPDATA%\Programs\ThingsWin, and adds a Start menu shortcut, a desktop
  shortcut and an entry in Settings > Apps. If the app was running, it is
  started again. Run it again after changing the code to update.

  No admin rights needed; nothing is written outside the current user's
  profile and HKCU.

  Your data, settings and stored sign-in are never touched, including by
  -Uninstall: they live in %LOCALAPPDATA%\ThingsWin, %APPDATA%\ThingsWin and
  Windows Credential Manager. Sign out in the app first to remove them.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\install.ps1
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    # Uninstall instead of installing.
    [switch]$Uninstall,
    # Install the exe that is already built instead of building first.
    [switch]$NoBuild,
    # Don't create a desktop shortcut.
    [switch]$NoDesktopShortcut
)

$ErrorActionPreference = 'Stop'

$AppName     = 'Things for Windows'
$AppId       = 'ThingsWin.Things'   # AppUserModelID; must match main.rs
$RunValue    = 'ThingsWin'          # autostart Run value; must match autostart.rs
$InstallDir  = Join-Path $env:LOCALAPPDATA 'Programs\ThingsWin'
$InstalledExe = Join-Path $InstallDir 'things-win.exe'
$StartMenuLnk = Join-Path ([Environment]::GetFolderPath('Programs')) "$AppName.lnk"
$DesktopLnk   = Join-Path ([Environment]::GetFolderPath('Desktop')) "$AppName.lnk"
$UninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\ThingsWin'

function Get-AppProcesses {
    @(Get-Process -Name 'things-win' -ErrorAction SilentlyContinue)
}

function Stop-App {
    # Asks the running app to quit (any build's `--quit` signals the same
    # named event), then waits. Returns $true if the app was running.
    $procs = Get-AppProcesses
    if ($procs.Count -eq 0) { return $false }
    Write-Host 'Closing the running app...'
    $quitter = @($InstalledExe, $BuiltExe) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($quitter) {
        Start-Process -FilePath $quitter -ArgumentList '--quit' -Wait
    }
    foreach ($p in $procs) {
        if (-not $p.WaitForExit(10000)) {
            Write-Warning "The app didn't close in 10 s; stopping it."
            Stop-Process -Id $p.Id -Force
            $p.WaitForExit(5000) | Out-Null
        }
    }
    return $true
}

if (-not ('ThingsWinShortcut' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class ThingsWinShortcut {
    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    class CShellLink {}

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("000214F9-0000-0000-C000-000000000046")]
    interface IShellLinkW {
        void GetPath(IntPtr pszFile, int cch, IntPtr pfd, int fFlags);
        void GetIDList(out IntPtr ppidl);
        void SetIDList(IntPtr pidl);
        void GetDescription(IntPtr pszName, int cch);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string pszName);
        void GetWorkingDirectory(IntPtr pszDir, int cch);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string pszDir);
        void GetArguments(IntPtr pszArgs, int cch);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string pszArgs);
        void GetHotkey(out short pwHotkey);
        void SetHotkey(short wHotkey);
        void GetShowCmd(out int piShowCmd);
        void SetShowCmd(int iShowCmd);
        void GetIconLocation(IntPtr pszIconPath, int cch, out int piIcon);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string pszIconPath, int iIcon);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string pszPathRel, int dwReserved);
        void Resolve(IntPtr hwnd, int fFlags);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string pszFile);
    }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("0000010b-0000-0000-C000-000000000046")]
    interface IPersistFile {
        void GetClassID(out Guid pClassID);
        [PreserveSig] int IsDirty();
        void Load([MarshalAs(UnmanagedType.LPWStr)] string pszFileName, int dwMode);
        void Save([MarshalAs(UnmanagedType.LPWStr)] string pszFileName, bool fRemember);
        void SaveCompleted([MarshalAs(UnmanagedType.LPWStr)] string pszFileName);
        void GetCurFile([MarshalAs(UnmanagedType.LPWStr)] out string ppszFileName);
    }

    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    struct PropertyKey { public Guid fmtid; public int pid; }

    [StructLayout(LayoutKind.Explicit, Size = 16)]
    struct PropVariant {
        [FieldOffset(0)] public ushort vt;
        [FieldOffset(8)] public IntPtr p;
    }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99")]
    interface IPropertyStore {
        void GetCount(out uint cProps);
        void GetAt(uint iProp, out PropertyKey pkey);
        void GetValue(ref PropertyKey key, out PropVariant pv);
        void SetValue(ref PropertyKey key, ref PropVariant pv);
        void Commit();
    }

    // Creates a shortcut that carries the app's AppUserModelID, so the
    // pinned/Start menu icon groups with the running window and toasts show
    // the app's name and icon.
    public static void Create(string lnkPath, string target, string workDir, string description, string appId) {
        var link = (IShellLinkW)new CShellLink();
        link.SetPath(target);
        link.SetWorkingDirectory(workDir);
        link.SetDescription(description);
        link.SetIconLocation(target, 0);

        var store = (IPropertyStore)link;
        var key = new PropertyKey { fmtid = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), pid = 5 };
        var pv = new PropVariant { vt = 31 /* VT_LPWSTR */, p = Marshal.StringToCoTaskMemUni(appId) };
        try {
            store.SetValue(ref key, ref pv);
            store.Commit();
        } finally {
            Marshal.FreeCoTaskMem(pv.p);
        }
        ((IPersistFile)link).Save(lnkPath, true);
    }
}
'@
}

$RepoRoot = Split-Path -Parent $PSScriptRoot
$BuiltExe = Join-Path $RepoRoot 'target\release\things-win.exe'

if ($Uninstall) {
    Stop-App | Out-Null
    foreach ($lnk in @($StartMenuLnk, $DesktopLnk)) {
        if (Test-Path $lnk) { Remove-Item $lnk -Force }
    }
    Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name $RunValue -ErrorAction SilentlyContinue
    if (Test-Path $UninstallKey) { Remove-Item $UninstallKey -Recurse -Force }
    $aumidKey = "HKCU:\Software\Classes\AppUserModelId\$AppId"
    if (Test-Path $aumidKey) { Remove-Item $aumidKey -Recurse -Force }
    if (Test-Path $InstallDir) { Remove-Item $InstallDir -Recurse -Force }
    Write-Host "$AppName is uninstalled. Your data and sign-in were kept."
    return
}

# --- Build ---
$WasRunning = $false
if (-not $NoBuild) {
    # Cargo can't replace an exe that is running, so a copy started from
    # target\release has to close before the build (the installed copy can
    # keep running until the build is done).
    $fromBuildDir = Get-AppProcesses | Where-Object { $_.Path -and ($_.Path -ieq $BuiltExe) }
    if ($fromBuildDir) { $WasRunning = Stop-App }

    Write-Host 'Building the release exe...'
    Push-Location $RepoRoot
    try {
        cargo build --release -p things-win
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit $LASTEXITCODE); nothing was installed." }
    } finally {
        Pop-Location
    }
}
if (-not (Test-Path $BuiltExe)) { throw "No build at $BuiltExe. Run without -NoBuild." }

$Version = (Select-String -Path (Join-Path $RepoRoot 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$Commit = (git -C $RepoRoot rev-parse --short HEAD 2>$null)
if ($Commit) {
    if (git -C $RepoRoot status --porcelain 2>$null) { $Commit = "$Commit+changes" }
    $DisplayVersion = "$Version ($Commit)"
} else {
    $DisplayVersion = $Version
}

# --- Install ---
if (Stop-App) { $WasRunning = $true }
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -Path $BuiltExe -Destination $InstalledExe -Force
Copy-Item -Path $PSCommandPath -Destination (Join-Path $InstallDir 'install.ps1') -Force

[ThingsWinShortcut]::Create($StartMenuLnk, $InstalledExe, $InstallDir, $AppName, $AppId)
if ($NoDesktopShortcut) {
    if (Test-Path $DesktopLnk) { Remove-Item $DesktopLnk -Force }
} else {
    [ThingsWinShortcut]::Create($DesktopLnk, $InstalledExe, $InstallDir, $AppName, $AppId)
}

# Settings > Apps entry. The uninstaller is the copy of this script.
$uninstallCmd = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$InstallDir\install.ps1`" -Uninstall"
New-Item -Path $UninstallKey -Force | Out-Null
$props = @{
    DisplayName     = $AppName
    DisplayVersion  = $DisplayVersion
    DisplayIcon     = "$InstalledExe,0"
    Publisher       = 'Personal build'
    InstallLocation = $InstallDir
    UninstallString = $uninstallCmd
    QuietUninstallString = $uninstallCmd
}
foreach ($k in $props.Keys) {
    New-ItemProperty -Path $UninstallKey -Name $k -Value $props[$k] -PropertyType String -Force | Out-Null
}
foreach ($k in @('NoModify', 'NoRepair')) {
    New-ItemProperty -Path $UninstallKey -Name $k -Value 1 -PropertyType DWord -Force | Out-Null
}
$sizeKb = [int]((Get-Item $InstalledExe).Length / 1KB)
New-ItemProperty -Path $UninstallKey -Name 'EstimatedSize' -Value $sizeKb -PropertyType DWord -Force | Out-Null

# The app rewrites the autostart entry with its own path when it starts, so
# starting the installed copy moves "Start with Windows" over to it.
if ($WasRunning) {
    # Back into the tray rather than popping a window over whatever you're doing.
    Write-Host 'Starting the updated app in the tray...'
    Start-Process -FilePath $InstalledExe -ArgumentList '--minimized' -WorkingDirectory $InstallDir
}

Write-Host "Installed $AppName $DisplayVersion to $InstallDir"
