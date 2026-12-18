# AV Light Tools - PowerShell profile for avlt.exe
#
# Dot-source this file from your $PROFILE (PowerShell 7 or Windows PowerShell 5.1):
#
#     . "$HOME\av-light-tools\profile\avlt-profile.ps1"
#
# What it does, in this session only (nothing is installed, nothing is written):
#   1. Finds avlt.exe and puts its folder on PATH, so `avlt` works anywhere.
#   2. Defines the old command names (scan, netinfo, calc-subnet, edid-list,
#      mp3, setip...) as thin wrappers around `avlt <group> <command>`.
#   3. Adds Tab completion for `avlt`: groups, subcommands, flags and presets.
#
# Where avlt.exe is looked for, in order:
#   $env:AVLT_EXE (full path to the exe), `avlt` already on PATH, then
#   $HOME\bin, $HOME\Tools\avlt, $env:LOCALAPPDATA\Programs\avlt, $HOME\Downloads.
#
# Set $AvltNoShortcuts = $true before dot-sourcing to keep only `avlt` + completion.

# --- 1. Locate avlt.exe ------------------------------------------------------
$global:AvltExe = $null
& {
    $candidates = New-Object System.Collections.Generic.List[string]
    if ($env:AVLT_EXE) { $candidates.Add($env:AVLT_EXE) }
    $onPath = Get-Command avlt.exe -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($onPath) { $candidates.Add($onPath.Source) }
    foreach ($dir in @(
            (Join-Path $HOME 'bin'),
            (Join-Path $HOME 'Tools\avlt'),
            $(if ($env:LOCALAPPDATA) { Join-Path $env:LOCALAPPDATA 'Programs\avlt' }),
            (Join-Path $HOME 'Downloads'))) {
        if ($dir) { $candidates.Add((Join-Path $dir 'avlt.exe')) }
    }
    foreach ($c in $candidates) {
        if (Test-Path -LiteralPath $c -PathType Leaf) {
            $global:AvltExe = (Resolve-Path -LiteralPath $c).Path
            break
        }
    }
}

if (-not $global:AvltExe) {
    Write-Host "avlt: avlt.exe not found. Set `$env:AVLT_EXE to its full path, or copy it to $HOME\bin." -ForegroundColor Yellow
    return
}

# Put the exe's folder on PATH for this session (once).
& {
    $dir   = Split-Path -Parent $global:AvltExe
    $parts = $env:PATH -split [IO.Path]::PathSeparator
    if ($parts -notcontains $dir) { $env:PATH = $dir + [IO.Path]::PathSeparator + $env:PATH }
}

# --- 2. Old command names -> avlt ---------------------------------------------
# name = the avlt arguments it stands for. Extra arguments are passed through,
# e.g. `portcheck 10.0.0.5 80` -> `avlt net portcheck 10.0.0.5 80`.
$global:AvltShortcuts = [ordered]@{
    # calc
    'calc-subnet'      = 'calc subnet'
    'calc-screen'      = 'calc screen'
    'calc-ledwall'     = 'calc ledwall'
    'calc-bitrate'     = 'calc bitrate'
    'calc-avoip'       = 'calc avoip'
    'calc-projector'   = 'calc projector'
    'calc-pixelpitch'  = 'calc pixelpitch'
    'calc-brightness'  = 'calc brightness'
    'calc-viewangle'   = 'calc viewangle'
    'calc-camera'      = 'calc camera'
    'calc-audiobw'     = 'calc audiobw'
    'calc-speaker'     = 'calc speaker'
    'calc-cable'       = 'calc cable'
    'calc-dsp'         = 'calc dsp'
    # edid
    'edid-list'        = 'edid list'
    'edid-info'        = 'edid info'
    'edid-check'       = 'edid check'
    'edid-diff'        = 'edid diff'
    'edid-dump'        = 'edid dump'
    # net
    'netinfo'          = 'net info'
    'myip'             = 'net myip'
    'scan'             = 'net scan'
    'portcheck'        = 'net portcheck'
    'portscan'         = 'net portscan'
    'whoison'          = 'net whoison'
    'pingmulti'        = 'net pingmulti'
    'latency'          = 'net latency'
    'speed'            = 'net speed'
    'connections'      = 'net connections'
    'speedtest'        = 'net speedtest'
    'flushdns'         = 'net flushdns'
    'reset-nic'        = 'net reset-nic'
    'setip'            = 'net setip'
    # sys
    'sysinfo'          = 'sys info'
    'tele'             = 'sys tele'
    'top'              = 'sys top'
    'killp'            = 'sys killp'
    'usb'              = 'sys usb'
    'disks'            = 'sys disks'
    'monitors'         = 'sys monitors'
    'monitors-arrange' = 'sys monitors-arrange'
    'audio'            = 'sys audio'
    'services-audio'   = 'sys services-audio'
    'startup'          = 'sys startup'
    'battery'          = 'sys battery'
    'cleanup'          = 'sys cleanup'
    # util
    'backup'           = 'util backup'
    'search'           = 'util search'
    'weather'          = 'util weather'
    'timer'            = 'util timer'
    # media
    'mp3'              = 'media convert --preset mp3'
    'mp3-low'          = 'media convert --preset mp3-low'
    'aac'              = 'media convert --preset aac'
    'opus'             = 'media convert --preset opus'
    'flac'             = 'media convert --preset flac'
    'wav16'            = 'media convert --preset wav16'
    'wav24'            = 'media convert --preset wav24'
    'normalize'        = 'media normalize'
    'trim-audio'       = 'media trim'
    'extract-audio'    = 'media extract'
    'resample'         = 'media resample'
    'probe'            = 'media probe'
    'probe-audio'      = 'media probe'
    # ndi
    'ndi-launch'       = 'ndi launch'
    'ndi-check'        = 'ndi check'
    'ndi-services'     = 'ndi services'
    'ndi-config'       = 'ndi config'
    # terminal UI (replaces the old interactive menus and the GUI)
    'tools'            = 'tui'
    'avtui'            = 'tui'
}

if (-not $AvltNoShortcuts) {
    foreach ($__avltName in $global:AvltShortcuts.Keys) {
        $__avltArgs = ($global:AvltShortcuts[$__avltName] -split ' ' | ForEach-Object { "'$_'" }) -join ' '
        # An alias beats a function (the old toolkit defined `setip` as an alias): drop it.
        if (Test-Path "alias:$__avltName") { Remove-Item "alias:$__avltName" -Force -ErrorAction SilentlyContinue }
        Set-Item -Path "function:global:$__avltName" `
            -Value ([scriptblock]::Create("& `$global:AvltExe $__avltArgs @args"))
    }
    Remove-Variable __avltName, __avltArgs -ErrorAction SilentlyContinue
}

# List the shortcuts: `avlt-help` (or `avlt-help net` to filter).
function global:avlt-help {
    param([string]$Filter)
    foreach ($k in $global:AvltShortcuts.Keys) {
        $v = $global:AvltShortcuts[$k]
        if (-not $Filter -or $k -like "*$Filter*" -or $v -like "*$Filter*") {
            '{0,-18} avlt {1}' -f $k, $v
        }
    }
}

# --- 3. Tab completion ---------------------------------------------------------
$global:AvltTree = @{
    ''     = @('calc', 'edid', 'net', 'sys', 'media', 'ndi', 'util', 'tui', 'help')
    'calc' = @('subnet', 'screen', 'ledwall', 'bitrate', 'avoip', 'projector', 'pixelpitch',
               'brightness', 'viewangle', 'camera', 'audiobw', 'speaker', 'cable', 'dsp', 'help')
    'edid' = @('list', 'info', 'check', 'diff', 'dump', 'help')
    'net'  = @('info', 'myip', 'scan', 'portcheck', 'portscan', 'whoison', 'pingmulti', 'latency',
               'speed', 'connections', 'speedtest', 'flushdns', 'reset-nic', 'setip', 'help')
    'sys'  = @('info', 'tele', 'top', 'killp', 'usb', 'disks', 'monitors', 'monitors-arrange',
               'battery', 'startup', 'audio', 'services-audio', 'cleanup', 'help')
    'media'= @('convert', 'normalize', 'trim', 'extract', 'resample', 'channels', 'probe', 'help')
    'ndi'  = @('launch', 'check', 'services', 'config', 'help')
    'util' = @('backup', 'search', 'weather', 'timer', 'help')
}
$global:AvltValues = @{
    '--preset'   = @('mp3', 'mp3-low', 'aac', 'opus', 'flac', 'wav16', 'wav24')
    '-p'         = @('mp3', 'mp3-low', 'aac', 'opus', 'flac', 'wav16', 'wav24')
    '--channels' = @('mono', 'stereo')
}

Register-ArgumentCompleter -Native -CommandName avlt, avlt.exe -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)

    # Words typed before the one being completed (skip the command itself).
    $words = @($commandAst.CommandElements |
        Where-Object { $_.Extent.EndOffset -lt $cursorPosition -or
                       ($_.Extent.EndOffset -eq $cursorPosition -and -not $wordToComplete) } |
        Select-Object -Skip 1 | ForEach-Object { $_.Extent.Text })
    $positional = @($words | Where-Object { $_ -notlike '-*' })
    $prev = if ($words.Count) { $words[-1] } else { '' }

    if ($global:AvltValues.ContainsKey($prev)) {
        $list = $global:AvltValues[$prev]
    } elseif ($wordToComplete -like '-*') {
        $list = @('--json', '--help', '--version', '--yes', '--out', '--iface', '--preset')
    } elseif ($positional.Count -eq 0) {
        $list = $global:AvltTree['']
    } elseif ($positional.Count -eq 1 -and $global:AvltTree.ContainsKey($positional[0])) {
        $list = $global:AvltTree[$positional[0]]
    } else {
        return   # let PowerShell complete file names
    }

    $list | Where-Object { $_ -like "$wordToComplete*" } | ForEach-Object {
        [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
    }
}
