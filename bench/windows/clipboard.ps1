# Copies, cuts and pastes files and pictures between the example `clipboard`, the clipboard of .NET, the Shell's own menu
# and, with -Explorer, a window of Explorer (D-0063, D-0072); see docs/development.md. It replaces what is on the clipboard of the session it
# runs in, and never says what was there before.
#
#   powershell -NoProfile -STA -ExecutionPolicy Bypass -File clipboard.ps1 -Peer path\to\clipboard.exe [-Explorer]
param([Parameter(Mandatory)][string]$Peer, [switch]$Explorer)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
# A program that has files, and keeps what it is told of them.
Add-Type -ReferencedAssemblies System.Windows.Forms -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;
public class Source : IDataObject {
    public readonly List<string> Told = new List<string>();
    readonly Dictionary<short, byte[]> has = new Dictionary<short, byte[]>();
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern uint RegisterClipboardFormat(string name);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClipboardFormatName(uint format, StringBuilder name, int most);
    [DllImport("kernel32")] static extern IntPtr GlobalAlloc(uint flags, UIntPtr size);
    [DllImport("kernel32")] static extern IntPtr GlobalLock(IntPtr memory);
    [DllImport("kernel32")] static extern bool GlobalUnlock(IntPtr memory);
    [DllImport("ole32")] static extern int OleSetClipboard(IDataObject data);
    [DllImport("ole32")] static extern void ReleaseStgMedium(ref STGMEDIUM medium);
    [DllImport("shell32")] static extern int SHCreateStdEnumFmtEtc(uint count, FORMATETC[] formats, out IEnumFORMATETC all);
    public Source(string[] paths, int effect) {
        var list = new List<byte>(new byte[20]);
        list[0] = 20;
        list[16] = 1;
        list.AddRange(Encoding.Unicode.GetBytes(string.Join("\0", paths) + "\0\0"));
        has[15] = list.ToArray();
        has[(short)RegisterClipboardFormat("Preferred DropEffect")] = BitConverter.GetBytes(effect);
    }
    public int Copy() { return OleSetClipboard(this); }
    public void GetData(ref FORMATETC format, out STGMEDIUM medium) {
        medium = new STGMEDIUM();
        byte[] bytes;
        if (!has.TryGetValue(format.cfFormat, out bytes)) throw new COMException("", unchecked((int)0x80040064));
        var memory = GlobalAlloc(2, (UIntPtr)bytes.Length);
        Marshal.Copy(bytes, 0, GlobalLock(memory), bytes.Length);
        GlobalUnlock(memory);
        medium.tymed = TYMED.TYMED_HGLOBAL;
        medium.unionmember = memory;
    }
    public int QueryGetData(ref FORMATETC format) { return has.ContainsKey(format.cfFormat) ? 0 : unchecked((int)0x80040064); }
    public void SetData(ref FORMATETC format, ref STGMEDIUM medium, bool release) {
        var name = new StringBuilder(80);
        GetClipboardFormatName((uint)(ushort)format.cfFormat, name, 80);
        Told.Add(name + " " + Marshal.ReadInt32(GlobalLock(medium.unionmember)));
        GlobalUnlock(medium.unionmember);
        if (release) ReleaseStgMedium(ref medium);
    }
    public IEnumFORMATETC EnumFormatEtc(DATADIR direction) {
        var formats = new List<FORMATETC>();
        foreach (var format in has.Keys) formats.Add(new FORMATETC {
            cfFormat = format, dwAspect = DVASPECT.DVASPECT_CONTENT, lindex = -1, tymed = TYMED.TYMED_HGLOBAL });
        IEnumFORMATETC all;
        SHCreateStdEnumFmtEtc((uint)formats.Count, formats.ToArray(), out all);
        return all;
    }
    public void GetDataHere(ref FORMATETC format, ref STGMEDIUM medium) { throw new NotImplementedException(); }
    public int GetCanonicalFormatEtc(ref FORMATETC given, out FORMATETC same) { same = given; same.ptd = IntPtr.Zero; return 0x40130; }
    public int DAdvise(ref FORMATETC format, ADVF flags, IAdviseSink sink, out int number) { number = 0; return unchecked((int)0x80040003); }
    public void DUnadvise(int number) { throw new NotImplementedException(); }
    public int EnumDAdvise(out IEnumSTATDATA all) { all = null; return unchecked((int)0x80040003); }
}
'@
[void][Windows.Forms.Application]::OleRequired()
$Peer = (Resolve-Path $Peer).Path
$tab = [string][char]9
$root = Join-Path $PSScriptRoot ('clipboard-' + [guid]::NewGuid())
$from, $into = (Join-Path $root 'from'), (Join-Path $root 'into')
[void](New-Item -ItemType Directory $from, $into)
$paths = (Join-Path $from 'one #1 100%.txt'), (Join-Path $from "tw$([char]0xf8) & $([char]0x4e09).txt")

function Check([bool]$holds, [string]$what) { if (-not $holds) { throw $what } }
function Fill { foreach ($path in $paths) { [IO.File]::WriteAllText($path, 'a file') } }
function Until([string]$what, [scriptblock]$holds, [int]$seconds = 8) {
    $end = (Get-Date).AddSeconds($seconds)
    while (-not (& $holds)) {
        Check ((Get-Date) -lt $end) $what
        # What this program has on the clipboard is asked of it by messages.
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 10
    }
}
# What the example answers, while this program goes on answering for what it has on the clipboard itself. A bare -- would be
# this shell's own.
function Ask {
    $start = New-Object Diagnostics.ProcessStartInfo $Peer
    $start.Arguments = ($args | ForEach-Object { '"' + $_ + '"' }) -join ' '
    $start.UseShellExecute, $start.CreateNoWindow, $start.RedirectStandardOutput = $false, $true, $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $script:took = [Diagnostics.Stopwatch]::StartNew()
    $process = [Diagnostics.Process]::Start($start)
    $said = $process.StandardOutput.ReadToEndAsync()
    Until 'the example does not end' { $process.HasExited -and $said.IsCompleted } 20
    $script:took.Stop()
    $said.Result.TrimEnd() -split "\r?\n"
}
function Says([string[]]$wanted, [string[]]$said) {
    Check (($said -join '|') -ceq ($wanted -join '|')) "it said '$($said -join '|')' and not '$($wanted -join '|')'"
}
function Listed([string]$act) { (@($act) + $paths) -join $tab }
function Effect {
    $said = [Windows.Forms.Clipboard]::GetData('Preferred DropEffect')
    if ($said) { [BitConverter]::ToInt32($said.ToArray(), 0) } else { 'none' }
}
function Moved { @(Get-ChildItem $into).Count -eq 2 -and -not @(Get-ChildItem $from).Count }
function Back { Get-ChildItem $into | Remove-Item; Fill }
# A program that copies has the clipboard open until whoever copied last has answered that it heard so. That can be this
# one, and .NET does not answer while it tries again.
function Filled {
    foreach ($again in 1..5) {
        try { return [Windows.Forms.Clipboard]::ContainsFileDropList() } catch { [Windows.Forms.Application]::DoEvents() }
    }
    throw 'the clipboard stays open'
}
function Empty { -not (Filled) }

try {
    Fill
    foreach ($act in 'copy', 'cut') {
        # Into itself, twice: a look is no paste.
        Says ('written true', (Listed $act), (Listed $act)) (Ask $act @paths '--' files '--' files)
        # It has ended, and what it copied is there for the next one and for everybody else.
        Says ('any true', (Listed $act)) (Ask any '--' files)
        Check (((Get-Clipboard -Format FileDropList).FullName -join '|') -ceq ($paths -join '|')) 'Get-Clipboard has other files'
        $effect = Effect
        Check ($effect -eq $(if ($act -eq 'cut') { 2 } else { 1 })) "the effect of $act is $effect"
        "$act, itself, one another, Get-Clipboard: effect $effect"
    }
    Says ('written true', 'any false', 'no files', 'text words') (Ask write words '--' any '--' files '--' text)
    # A letter of two units, half of one, a line that ends, and more than anybody types.
    $text = "w$([char]0xf6)rds $([char]::ConvertFromUtf32(0x1f389))"
    Says ('written true', "text $text") (Ask write $text '--' text)
    Check ([Windows.Forms.Clipboard]::GetText() -ceq $text) "the clipboard has '$([Windows.Forms.Clipboard]::GetText())'"
    [Windows.Forms.Clipboard]::SetText("$text $([char]0xd83c)|$([char]10)and more")
    Says "text $text $([char]0xfffd)|${tab}and more" (Ask text)
    Says ('written true', 'length 9000000') (Ask repeat 'A line of a text. ' 500000 '--' length)
    Check ([Windows.Forms.Clipboard]::GetText().Length -eq 9000000) 'of a long text a part is missing'
    'text: itself and both ways, and 9 MB of it'
    Set-Clipboard -Path $paths
    Says (Listed 'copy') (Ask files)
    'Set-Clipboard -Path: copy'

    # The Shell puts them there and takes them away as its menu does, in this process.
    $shell = New-Object -ComObject Shell.Application
    foreach ($act in 'copy', 'cut') {
        Back
        $item = $shell.NameSpace($from).ParseName((Split-Path $paths[0] -Leaf))
        $item.InvokeVerb($act)
        Until "the Shell does not $act" { Filled }
        Says (@($act, $paths[0]) -join $tab) (Ask files)
        $said = Ask paste $into
        Says ($(if ($act -eq 'cut') { 'moved 1' } else { 'copied 1' })) $said
        Check ((Test-Path -LiteralPath $paths[0]) -eq ($act -eq 'copy')) "after $act the file is in the wrong place"
        Check ((Empty) -eq ($act -eq 'cut')) "after $act the clipboard is in the wrong state"
        Back
        Says 'written true' (Ask $act @paths)
        $shell.NameSpace($into).Self.InvokeVerb('paste')
        Until "the Shell does not paste what was given to $act" { @(Get-ChildItem $into).Count -eq 2 } 15
        Until "what was given to $act is in the wrong place" { @(Get-ChildItem $from).Count -eq $(if ($act -eq 'cut') { 0 } else { 2 }) } 15
        "the Shell's menu: $act both ways"
    }

    # What the program hears in which they were cut: nothing for a look, and that it has nothing to delete once they moved.
    Back
    $source = [Source]::new([string[]]$paths, 2)
    Check ($source.Copy() -eq 0) 'the source cannot copy'
    Says ((Listed 'cut'), (Listed 'cut')) (Ask files '--' files)
    Check ($source.Told.Count -eq 0) "it was told '$($source.Told -join ', ')' for a look"
    Says ('moved 2', 'no files') (Ask paste $into '--' files)
    Check (Moved) 'the files were not moved'
    $told = $source.Told -join ', '
    Check ($told -ceq 'Performed DropEffect 0, Paste Succeeded 2') "it was told '$told'"
    Check (Empty) 'the list is still there'
    "the source of a cut is told: $told"

    # .NET gives a bitmap and nothing else, and finds one beside the file that the example gives.
    $given, $had = (Join-Path $root 'given.png'), (Join-Path $root 'had.png')
    $image = New-Object Drawing.Bitmap 3, 2
    foreach ($x in 0..2) { foreach ($y in 0, 1) { $image.SetPixel($x, $y, [Drawing.Color]::FromArgb(10 * $x, 20 * $y, 30)) } }
    function Same($other) {
        Check ($other.Width -eq 3 -and $other.Height -eq 2) 'the picture has another size'
        foreach ($x in 0..2) {
            foreach ($y in 0, 1) {
                Check ($other.GetPixel($x, $y).ToArgb() -eq $image.GetPixel($x, $y).ToArgb()) "another colour at $x, $y"
            }
        }
    }
    [Windows.Forms.Clipboard]::SetImage($image)
    $said = Ask pictured '--' any '--' save $had
    Check (($said -join '|') -cmatch '^pictured true\|any false\|saved \d+$') "it said '$($said -join '|')' to a bitmap"
    $read = [Drawing.Image]::FromFile($had)
    Same $read
    $read.Dispose()
    $image.Save($given, [Drawing.Imaging.ImageFormat]::Png)
    $length = (Get-Item $given).Length
    Says ('written true', 'no text', "saved $length") (Ask picture $given '--' text '--' save $had)
    Same ([Windows.Forms.Clipboard]::GetImage())
    'pictures: a bitmap to it, a file and a bitmap from it'

    # A program that does not answer. It says that it has something and then sleeps.
    foreach ($kind in @('files', 'SetData([Windows.Forms.DataFormats]::FileDrop, [string[]]@(''C:\a''))', 'no files'),
                      @('text', 'SetText(''words'')', 'no text')) {
        $deaf = '$ProgressPreference = ''SilentlyContinue''; Add-Type -AssemblyName System.Windows.Forms; $data = New-Object Windows.Forms.DataObject; $data.' + $kind[1] +
            '; [Windows.Forms.Clipboard]::SetDataObject($data, $false); [Console]::Out.WriteLine(1); [Threading.Thread]::Sleep(60000)'
        $start = New-Object Diagnostics.ProcessStartInfo 'powershell'
        $start.Arguments = '-NoProfile -STA -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($deaf))
        $start.UseShellExecute, $start.CreateNoWindow, $start.RedirectStandardOutput = $false, $true, $true
        $owner = [Diagnostics.Process]::Start($start)
        try {
            [void]$owner.StandardOutput.ReadLine()
            Says $kind[2] (Ask $kind[0])
            $seconds = $took.Elapsed.TotalSeconds
            Check ($seconds -lt 3) "it waited for $seconds s"
            '{0} of a program that does not answer: given up after {1:0.00} s, with its start' -f $kind[0], $seconds
        } finally { $owner.Kill(); $owner.WaitForExit() }
    }

    if ($Explorer) {
        # Two that copy at once, in windows of their own: each is told so by the other while it waits for its turn.
        $line = (@('copy') + $paths) -join $tab
        $two = foreach ($one in 1, 2) {
            $start = New-Object Diagnostics.ProcessStartInfo $Peer
            $start.UseShellExecute, $start.RedirectStandardOutput, $start.RedirectStandardInput = $false, $true, $true
            [Diagnostics.Process]::Start($start)
        }
        try {
            foreach ($one in $two) { while ($one.StandardOutput.ReadLine() -ne 'ready') { } }
            foreach ($one in $two) { $one.StandardInput.Write(($line + [char]10) * 60); $one.StandardInput.Flush() }
            foreach ($one in $two) {
                for ($count = 0; $count -lt 60) {
                    $said = $one.StandardOutput.ReadLine()
                    if ($said -like 'written*') { $count++; Check ($said -eq 'written true') "copy $count of 60 was not taken" }
                }
            }
            'two that copy sixty times each at once: all of it was taken'
        } finally { foreach ($one in $two) { $one.StandardInput.Close(); if (-not $one.WaitForExit(5000)) { $one.Kill() } } }

        Add-Type -Namespace Native -Name Hand -MemberDefinition @'
[DllImport("user32")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32")] public static extern void mouse_event(uint what, int x, int y, uint data, UIntPtr extra);
'@
        $keys = New-Object -ComObject WScript.Shell
        function Open([string]$folder, [int]$left) {
            Start-Process explorer.exe $folder
            $found = $null
            Until "no window of $folder" {
                $script:found = @($shell.Windows() | Where-Object { $_.Document.Folder.Self.Path -eq $folder })[0]
                $null -ne $script:found
            } 30
            $script:found.Left, $script:found.Top, $script:found.Width, $script:found.Height = $left, 0, 620, 520
            Start-Sleep 1
            $script:found
        }
        # In the empty part of the folder, as a person would: that is what has the keys then.
        function Click($window) {
            [void][Native.Hand]::SetCursorPos($window.Left + 480, $window.Top + 430)
            foreach ($what in 2, 4) { [Native.Hand]::mouse_event($what, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 100 }
            Start-Sleep -Milliseconds 500
        }
        Back
        $here, $there = (Open $from 0), (Open $into 640)
        try {
            foreach ($act in 'copy', 'cut') {
                Back
                [Windows.Forms.Clipboard]::Clear()
                Until 'Explorer does not show the files' { @($here.Document.Folder.Items()).Count -eq 2 }
                Start-Sleep 1
                Click $here
                $keys.SendKeys('^a')
                Until 'Explorer does not select the files' { @($here.Document.SelectedItems()).Count -eq 2 }
                $keys.SendKeys($(if ($act -eq 'cut') { '^x' } else { '^c' }))
                Until "Explorer does not $act" { Filled }
                $said = (Ask files) -split $tab
                Check ($said[0] -ceq $act -and (($said[1..2] | Sort-Object) -join '|') -ceq (($paths | Sort-Object) -join '|')) "Explorer gave '$($said -join '|')'"
                Says ($(if ($act -eq 'cut') { 'moved 2' } else { 'copied 2' })) (Ask paste $into)
                Check ((Empty) -eq ($act -eq 'cut')) "after $act of Explorer the clipboard is in the wrong state"
                Back
                Start-Sleep 1
                Says 'written true' (Ask $act @paths)
                Click $there
                $keys.SendKeys('^v')
                Until "Explorer does not paste what was given to $act" { @(Get-ChildItem $into).Count -eq 2 } 15
                Until "what was given to $act is in the wrong place" { @(Get-ChildItem $from).Count -eq $(if ($act -eq 'cut') { 0 } else { 2 }) } 15
                $left = if (Empty) { 'nothing' } else { 'the list' }
                "a window of Explorer and its keys: $act both ways; after its paste the clipboard has $left"
            }
        } finally { $here.Quit(); $there.Quit() }
    }
    'as expected'
} catch {
    "NOT AS EXPECTED: $_ (line $($_.InvocationInfo.ScriptLineNumber))"
    exit 1
} finally {
    Remove-Item -Recurse -Force $root
}
