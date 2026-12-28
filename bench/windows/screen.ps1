# screen.ps1: gives a Windows guest a screen that its graphics card draws, for a card no monitor is connected to.
#
# Without one every window lies on a screen of another adapter. Vulkan then has the processor read each frame out of the
# card's memory, and OpenGL does not find the card: the card is there and is not what is tried. See docs/development.md.
#
#   screen.ps1 add FROM CARD [WIDTH HEIGHT]   installs the screen; as an administrator, from any shell
#   screen.ps1 only [-Width W] [-Height H]    makes it the only screen; on the desktop of the person who is signed in
#
# FROM is the folder with the unpacked "Driver Only" release of github.com/VirtualDrivers/Virtual-Display-Driver (MIT), a
# driver that runs outside of the kernel; checked with 26.12.3. CARD is the card's name in the device manager. The driver's
# publisher becomes one this system trusts. Do it on a layer over the guest's disk to have it gone again afterwards.
param(
    [Parameter(Mandatory)][ValidateSet('add', 'only')][string]$Do,
    [string]$From, [string]$Card, [int]$Width = 1280, [int]$Height = 800
)
$ErrorActionPreference = 'Stop'

if ($Do -eq 'add') {
    $From = (Resolve-Path $From).Path
    # The driver reads its settings from this place and no other.
    $settings = [xml](Get-Content -Raw "$From\vdd_settings.xml")
    $settings.SelectSingleNode('//gpu/friendlyname').InnerText = $Card
    $sizes = $settings.SelectSingleNode('//resolutions')
    $size = $sizes.SelectSingleNode('resolution').CloneNode($true)
    $size.SelectSingleNode('width').InnerText = $Width
    $size.SelectSingleNode('height').InnerText = $Height
    $size.SelectSingleNode('refresh_rate').InnerText = 60
    $sizes.InnerXml = $size.OuterXml
    $settings.SelectSingleNode('//global').InnerXml = '<g_refresh_rate>60</g_refresh_rate>'
    New-Item -ItemType Directory -Force C:\VirtualDisplayDriver | Out-Null
    $settings.Save('C:\VirtualDisplayDriver\vdd_settings.xml')

    # Nobody is asked whether to trust the publisher where there is no desktop to ask on.
    $signed = Get-AuthenticodeSignature "$From\MttVDD.cat"
    if ($signed.Status -ne 'Valid') { throw "the driver's signature is $($signed.Status)" }
    "signed by $($signed.SignerCertificate.Subject)"
    $trusted = New-Object Security.Cryptography.X509Certificates.X509Store 'TrustedPublisher', 'LocalMachine'
    $trusted.Open('ReadWrite'); $trusted.Add($signed.SignerCertificate); $trusted.Close()

    Add-Type -TypeDefinition @'
using System; using System.ComponentModel; using System.Runtime.InteropServices; using System.Text;
public static class Device {
    [StructLayout(LayoutKind.Sequential)] struct Info { public int Size; public Guid Class; public int Instance; public IntPtr Reserved; }
    [DllImport("setupapi.dll", SetLastError = true)] static extern IntPtr SetupDiCreateDeviceInfoList(ref Guid kind, IntPtr window);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiCreateDeviceInfoW(IntPtr set, string name, ref Guid kind, string description, IntPtr window, int flags, ref Info info);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiSetDeviceRegistryPropertyW(IntPtr set, ref Info info, int property, byte[] value, int size);
    [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiCallClassInstaller(int what, IntPtr set, ref Info info);
    [DllImport("newdev.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool UpdateDriverForPlugAndPlayDevicesW(IntPtr window, string id, string inf, int flags, out bool restart);
    static void Do(bool done, string what) { if (!done) throw new Exception(what + ": " + new Win32Exception(Marshal.GetLastWin32Error()).Message); }
    /// A device that no bus finds, and the driver for it.
    public static void Add(string id, string inf) {
        Guid display = new Guid("4d36e968-e325-11ce-bfc1-08002be10318");
        IntPtr set = SetupDiCreateDeviceInfoList(ref display, IntPtr.Zero);
        Info info = new Info(); info.Size = Marshal.SizeOf(typeof(Info));
        Do(SetupDiCreateDeviceInfoW(set, "Display", ref display, null, IntPtr.Zero, 1, ref info), "a device");
        byte[] name = Encoding.Unicode.GetBytes(id + "\0\0");
        Do(SetupDiSetDeviceRegistryPropertyW(set, ref info, 1, name, name.Length), "its name");
        Do(SetupDiCallClassInstaller(0x19, set, ref info), "its entry");
        bool restart; Do(UpdateDriverForPlugAndPlayDevicesW(IntPtr.Zero, id, inf, 1, out restart), "its driver");
        if (restart) Console.WriteLine("the system wants to be started again first");
    }
}
'@
    if (Get-PnpDevice | Where-Object { $_.HardwareID -contains 'Root\MttVDD' -and $_.Present }) { 'it is there already' }
    else { [Device]::Add('Root\MttVDD', "$From\MttVDD.inf") }
    Start-Sleep 3
    Get-CimInstance Win32_VideoController | ForEach-Object {
        "$($_.Name): $($_.Status), $($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution)"
    }
    exit
}

Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Screens {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Device {
        public int Size;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Name;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Text;
        public int Flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Id;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Key;
    }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Mode {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Name;
        public short Spec, Driver, Size, Extra;
        public int Fields, X, Y, Orientation, Fixed;
        public short Color, Duplex, Resolution, TrueType, Collate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Form;
        public short Pixels;
        public int Bits, Width, Height, Flags, Frequency, a, b, c, d, e, f, g, h;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplayDevicesW(string of, int at, ref Device device, int flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettingsW(string of, int at, ref Mode mode);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsExW(string of, ref Mode mode, IntPtr window, int flags, IntPtr more);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsExW(string of, IntPtr mode, IntPtr window, int flags, IntPtr more);
    const int On = 1, Primary = 4;                    // of a device
    const int Position = 0x20, Extent = 0x180000;     // what of a mode is meant
    const int Kept = 0x1, First = 0x10, Later = 0x10000000;
    static List<Device> All() {
        var all = new List<Device>();
        for (int at = 0; ; at++) {
            var one = new Device(); one.Size = Marshal.SizeOf(typeof(Device));
            if (!EnumDisplayDevicesW(null, at, ref one, 0)) return all;
            all.Add(one);
        }
    }
    static Mode New() { var mode = new Mode(); mode.Size = (short)Marshal.SizeOf(typeof(Mode)); return mode; }
    static void Ask(string what, int answer) { if (answer != 0) throw new Exception(what + " is refused: " + answer); }
    public static void Only(string text, int width, int height) {
        var all = All(); var chosen = all.Find(one => one.Text.Contains(text));
        if (chosen.Name == null) throw new Exception("there is no screen of " + text);
        var mode = New(); mode.Width = width; mode.Height = height; mode.Fields = Position | Extent;
        Ask("the size", ChangeDisplaySettingsExW(chosen.Name, ref mode, IntPtr.Zero, Kept | First | Later, IntPtr.Zero));
        foreach (var one in all) if (one.Name != chosen.Name && (one.Flags & On) != 0) {
            // One without a size is taken from the desktop.
            var none = New(); none.Fields = Position | Extent;
            Ask("to go without " + one.Text, ChangeDisplaySettingsExW(one.Name, ref none, IntPtr.Zero, Kept | Later, IntPtr.Zero));
        }
        Ask("the change", ChangeDisplaySettingsExW(null, IntPtr.Zero, IntPtr.Zero, 0, IntPtr.Zero));
    }
    public static void Say() {
        foreach (var one in All()) if ((one.Flags & On) != 0) {
            var mode = New(); EnumDisplaySettingsW(one.Name, -1, ref mode);
            Console.WriteLine("{0}: {1}x{2} at {3},{4}, {5} a second{6}", one.Text, mode.Width, mode.Height, mode.X, mode.Y, mode.Frequency, (one.Flags & Primary) != 0 ? ", the first" : "");
        }
    }
}
'@
[Screens]::Only('Virtual Display', $Width, $Height)
Start-Sleep 3
[Screens]::Say()
