"""Exercise Motion Lab on an explicitly selected emulator or authorized physical device."""
import argparse
import struct
import subprocess as sp
import time
from dataclasses import dataclass
from pathlib import Path

import device

PACKAGE = device.LAB_PACKAGE
ACTIVITY = device.LAB_ACTIVITY

@dataclass(frozen=True)
class Layout:
    width: int
    height: int
    left: int
    top: int
    squeeze: int
    stretch: int
    list_top: int
    list_bottom: int

    @property
    def center(self):
        return self.left + self.width // 2

    def list_y(self, part):
        # Preserve the probe's eighteen subdivisions of the three-row view.
        return self.list_top + (self.list_bottom - self.list_top) * part // 18



def rgb888(color):
    return color


def rounded565(color):
    return tuple(round(round(c*n/255)*255/n) for c,n in zip(color,(31,63,31)))


def replicated565(color):
    r, g, b = color
    return (r & 0xf8 | r >> 5, g & 0xfc | g >> 6, b & 0xf8 | b >> 5)


def run(apk, out, capture, backend):
    def report(message):
        device.record_check(out, message)

    def adb(*args):
        return device.adb(*map(str, args))

    def shell(*args):
        return device.shell(*args, activity=ACTIVITY)

    def screenshot():
        if device.PHYSICAL:
            device.require_focus(ACTIVITY)
        png = adb('exec-out', 'screencap', '-p')
        if device.PHYSICAL:
            device.require_focus(ACTIVITY)
        return png

    if capture:
        capture.mkdir(exist_ok=False)
    palette = None
    rest = {}

    def thumb_center(line, width, encode):
        ink = bytes(encode((114, 231, 190)))
        mask = [i for i in range(width) if line[3*i:3*i+3] == ink]
        if not mask or mask[-1] - mask[0] + 1 != len(mask):
            raise AssertionError('missing or fragmented Squeeze thumb')
        return (mask[0] + mask[-1]) / 2

    def viewport():
        output = adb('logcat', '-d', '--pid', pid, '-e',
                     'MotionLab viewport=|motion lab surface:').decode(errors='replace')
        for line in reversed(output.splitlines()):
            if 'motion lab surface:' in line:
                raise RuntimeError(line.split('motion lab surface:', 1)[1].strip())
            if 'MotionLab viewport=' in line:
                fields = dict(pair.split('=', 1) for pair in line.split('MotionLab ', 1)[1].split())
                return Layout(*map(int, fields['viewport'].split('x')),
                              *map(int, fields['origin'].split(',')),
                              *map(int, fields['tracks'].split(',')),
                              *map(int, fields['list'].split(',')))
        raise AssertionError('No MotionLab content viewport reported')

    def frame(label, top_right, bottom_right, landscape):
        nonlocal palette
        layout = viewport()
        width, height = layout.width, layout.height
        # A failed renderer may never get focus. Read the launch error above
        # before waiting for a window, and never capture another activity.
        if label in ('initial', 'resume', 'recreated') and not device.activity_focused(ACTIVITY):
            raise AssertionError('MotionLab not focused')
        png = screenshot()
        stride, rows = struct.unpack('>II', png[16:24])
        if ((width > height) != landscape or (stride > rows) != landscape
                or layout.left < 0 or layout.top < 0
                or layout.left + width > stride or layout.top + height > rows
                or not layout.top < layout.squeeze < layout.stretch < layout.list_top
                       < layout.list_bottom <= layout.top + height):
            raise AssertionError(f'{label}: viewport {width}x{height} on {stride}x{rows}')
        pixels = sp.check_output(['magick', 'png:-', '-depth', '8', 'rgb:-'], input=png)
        def pixel(x, y):
            off = (y * stride + layout.left + int(width*x))*3
            return tuple(pixels[off:off+3])

        # Calibrate on the backdrop and the initial empty lane. Some drivers
        # round RGB565, others truncate and expand by replicating the high bits.
        # The center band now contains drag/scroll indicators. Sample the
        # clear strip between that band and the top track instead.
        backdrop = pixel(.5, layout.top + int(height * .43))
        encoded = palette
        if encoded is None:
            samples = backdrop, pixel(.63, layout.squeeze)
            encoded = next((fn for fn in (rgb888, rounded565, replicated565)
                            if samples == (fn((16,25,35)), fn((37,56,74)))), None)
            if encoded is None:
                raise AssertionError(f'Unexpected surface palette: {samples}')
        if backdrop != encoded((16,25,35)):
            raise AssertionError('Background color encoding changed')
        for y, right, color in [(layout.squeeze, top_right, (114,231,190)),
                                (layout.stretch, bottom_right, (251,184,120))]:
            for side in (-1, 1):
                sample = pixel(0.5 + 0.13 * side, y)
                expected = encoded(color if (side > 0) == right else (37,56,74))
                if sample != expected:
                    raise AssertionError(f'{label} at {side},{y}: {sample} != {expected}')
        if label in ('initial','scroll','select','resume','landscape'):
            def read_row(part):
                return pixel(.67, layout.list_y(part))
            sample = read_row(3)
            if label=='initial' and sample!=encoded((49,61,100)):
                raise AssertionError(f'list origin: {sample}')
            if label=='scroll':
                if sample not in (encoded((24,39,55)),encoded((32,53,74))):
                    raise AssertionError(f'list did not scroll: {sample}')
                if any(read_row(y) == encoded((55,123,112)) for y in range(1,17)):
                    raise AssertionError('swipe activated a row')
            if label in ('select','resume','landscape') and sample!=encoded((55,123,112)):
                raise AssertionError(f'selection not restored: {sample}')
        # By the time the list has scrolled the top thumb has settled on
        # the right. Reuse these two verified frames for pixel calibration.
        if label in ('initial', 'scroll'):
            start = (layout.squeeze * stride + layout.left) * 3
            rest[label] = thumb_center(pixels[start:start + width*3], width, encoded)
        palette = encoded
        if capture and label in ('initial','select','landscape'):
            (capture / (label+'.png')).write_bytes(png)
        report(f'{label} {width} {height} {palette.__name__}')
        return layout

    def check(label, top_right, bottom_right, landscape=False):
        # A screenshot during Android's display rotation can contain a partially
        # rotated or faded surface. Wait for a complete frame, never replay input.
        deadline = time.monotonic() + 30
        while True:
            try:
                return frame(label, top_right, bottom_right, landscape)
            except AssertionError:
                if time.monotonic() >= deadline:
                    raise
                time.sleep(0.1)

    def open_lab():
        # am start -W can block indefinitely when the renderer fails before
        # the first frame. Wait for the process, then its frame or error above.
        shell('am', 'start', '-a', 'android.intent.action.MAIN', '-c',
              'android.intent.category.LAUNCHER', '-f', '0x10200000', '-n', ACTIVITY)
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            process = adb('shell', 'pidof', PACKAGE, '||', 'true').decode().strip()
            if process.isdigit():
                return process
            time.sleep(.1)
        raise RuntimeError('Launcher failed to start MotionLab')

    def returns(pid):
        return adb('logcat', '-d', '--pid', pid, '-e', 'MotionLab returned').count(b'MotionLab returned')

    with device.installed_app(apk, out, PACKAGE) as rotation_cmd:
        shell('am', 'force-stop', PACKAGE)
        pid = open_lab()
        layout = check('initial',False,False)
        x, top, bottom = layout.center, layout.squeeze, layout.stretch
        shell('input','swipe',x,top,x,bottom,400)
        check('release outside',False,False)
        def tap_top():
            if device.SDK < 31 and not device.PHYSICAL:
                # API 30 has no cmd input tap; launching two JVMs can take
                # longer than the entire transition.
                for down in (1, 0):
                    device.require_focus(ACTIVITY)
                    if b'OK' not in adb('emu', 'event', 'mouse', x, top, 0, down):
                        raise RuntimeError('Emulator did not accept touchscreen input')
            else:
                shell('cmd', 'input', 'tap', x, top)

        def wait_marker(name, trial):
            adb('logcat', '--pid', pid, '-e', f'MotionLab reversal_{name}.* trial={trial}', '-m', '1')

        for trial in range(1, 4):
            tap_top()
            wait_marker('window', trial)
            tap_top()
            wait_marker('frame', trial)
            after_png = screenshot()
            wait_marker('settled', trial)
            log = adb('logcat', '-d', '--pid', pid, '-e', f'MotionLab .* trial={trial}')
            values = dict(field.split('=', 1) for line in log.decode().splitlines()
                          for field in line.partition('MotionLab ')[2].split() if '=' in field)
            elapsed = int(values['input_ms'])
            # The last tenth of the 600 ms curve is too close to the endpoint
            # to distinguish a snap reliably. Only a late contact can retry.
            if elapsed >= 540:
                report(f'missed reversal trial={trial} input_ms={elapsed}')
                check('settled', False, False)
                continue
            start = float(values['reversal_from'])
            first = float(values['reversal_frame'])
            if not (0 < elapsed and .02 < start < .98):
                raise AssertionError(f'not mid-flight: input_ms={elapsed} reversal_from={start}')
            if not (0 < first < 1 and abs(first - start) <= .02):
                raise AssertionError(f'discontinuous reversal: from={start} frame={first}')
            later = float(values['reversal_later'])
            if not -1e-6 <= later < first:
                raise AssertionError(f'not returning left: frame={first} later={later}')
            line = sp.check_output(['magick','png:-','-crop',f'{layout.width}x1+{layout.left}+{top}',
                                    '-depth', '8', 'rgb:-'], input=after_png)
            after = thumb_center(line, layout.width, palette)
            report(f'reversal trial={trial} input_ms={elapsed} from={start:.5f} '
                   f'frame={first:.5f} later={later:.5f}')
            break
        else:
            raise AssertionError('could not inject mid-flight contact')
        check('reversed',False,False)
        shell('input','tap',x,top)
        check('squeeze',True,False)
        output = adb('logcat', '-d', '--pid', pid, '-e', 'MotionLab ').decode(errors='replace')
        def reported(key):
            prefix = f'MotionLab {key}='
            for line in output.splitlines():
                if prefix in line:
                    return line.split(prefix, 1)[1].strip()
            raise AssertionError(f'No {key} reported after first presentation')
        native_format = reported('format')
        active = reported('backend')
        adapter = reported('software_adapter') if backend else 'unknown'
        report(f'Backend: {active} software_adapter={adapter} Native format: {native_format}')
        if backend and active != device.BACKENDS[backend]:
            raise AssertionError(f'expected {backend}, got {active}')
        shell('input','tap',x,bottom)
        check('stretch',True,True)
        shell('input','swipe',x,layout.list_y(14),x,layout.list_y(2),420)
        check('scroll',True,True)
        left, right = rest['initial'], rest['scroll']
        expected = left + start * (right - left)
        if not (left < right and left - 2 <= after <= expected + 2):
            raise AssertionError(f'reversal pixel {after} outside [{left}, {expected}] ±2 px')
        report(f'reversal pixels L={left:.1f} R={right:.1f} from={expected:.1f} after={after:.1f}')
        shell('input','tap',x,layout.list_y(3))
        check('select',True,True)
        shell('input','keyevent','KEYCODE_HOME')
        device.until(lambda: not device.activity_focused(ACTIVITY), 'HOME did not leave MotionLab')
        if open_lab() != pid:
            raise AssertionError('Activity process restarted after HOME')
        check('resume',True,True)
        if (palette is not rgb888) != (native_format == 'R5G6B5_UNORM'):
            raise AssertionError('Geometry buffer and composited color precision disagree')
        shell('wm', rotation_cmd, 'lock', '1')
        layout = check('rotate',True,True,True)
        shell('input','tap',layout.center,layout.squeeze)
        check('post-rotate',False,True,True)
        time.sleep(.7)
        check('landscape',False,True,True)
        if pid != shell('pidof',PACKAGE):
            raise AssertionError('Activity process restarted')

        # A surface replacement is not an Activity replacement. CLEAR_TASK
        # must let the old android_main return without killing its process.
        count = returns(pid)
        started = shell('am', 'start', '-W', '-f', '0x10008000', '-n', ACTIVITY)
        if 'Status: ok' not in started:
            raise AssertionError('Could not recreate Activity')
        layout = check('recreated',False,False,True)
        shell('input','tap',layout.center,layout.squeeze)
        check('reactivated', True, False, True)
        if pid != shell('pidof', PACKAGE) or returns(pid) <= count:
            raise AssertionError('Old android_main did not return in the same process')
        report('MotionLab returned; Activity recreated in the same process')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    device.target_arguments(parser, required=False)
    parser.add_argument('emulator', nargs='?', help='legacy: emulator with Motion Lab already installed')
    parser.add_argument('--backend', choices=device.BACKENDS, help='install and exercise this variant')
    parser.add_argument('--capture', type=Path, help='new directory for verified frames')
    args = parser.parse_args()
    if args.emulator:
        if args.serial or args.physical or args.backend:
            parser.error('use --serial for a managed test; positional serial is for a preinstalled emulator')
        args.serial = args.emulator
    elif not args.serial or not args.backend:
        parser.error('managed tests require --serial and --backend')
    abi = device.select_device(parser, args)
    apk = None
    if args.backend:
        target = 'aarch64-linux-android' if abi == 'arm64-v8a' else 'x86_64-linux-android'
        apk = Path(__file__).parent / 'target/lab' / target / f'{args.backend}.apk'
        device.require(apk.is_file(), f'Build Motion Lab for {target} first')
    out = device.OUTPUT / device.DEVICE_LABEL / 'motion-lab' / (args.backend or 'installed') / str(time.time_ns())
    out.mkdir(parents=True, exist_ok=False)
    capture = args.capture or (out / 'frames' if args.backend else None)
    label = args.backend or 'installed'
    try:
        run(apk, out, capture, args.backend)
    except (device.SafetyStop, AssertionError, RuntimeError, OSError, ValueError, sp.SubprocessError) as error:
        device.record_check(out, f'FAIL lifecycle {label}: {error}')
        return 1
    device.record_check(out, f'PASS lifecycle {label}')
    return 0


if __name__ == '__main__':
    device.cli(main)
