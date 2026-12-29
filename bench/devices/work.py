"""work.py SCREEN LOG [carry]: in the guest, as root. Makes a pen, a pointer, a mouse and a touch screen as real devices and
works the example `pointers` with them. Every step is said in the program's own log, so that what the program heard stands
under what was done."""
import sys
import time

from evdev import AbsInfo, UInput, ecodes as e

width, height = map(int, sys.argv[1].split('x'))
log = open(sys.argv[2], 'a', buffering=1)
carries = sys.argv[3:] == ['carry']


def say(text):
    time.sleep(.25)
    print(f'--- {text}', file=log)


# One unit is a pixel. A desktop takes a tablet only if it says how large it is: ten units are a millimetre here.
axis = lambda extent: AbsInfo(0, 0, extent - 1, 0, 0, 10)
pen = UInput({e.EV_KEY: [e.BTN_TOOL_PEN, e.BTN_TOUCH, e.BTN_STYLUS, e.BTN_STYLUS2],
              e.EV_ABS: [(e.ABS_X, axis(width)), (e.ABS_Y, axis(height))]}, name='Xen test pen')
share = AbsInfo(0, 0, 65535, 0, 0, 1)
pointer = UInput({e.EV_KEY: [e.BTN_LEFT, e.BTN_RIGHT, e.BTN_MIDDLE],
                  e.EV_ABS: [(e.ABS_X, share), (e.ABS_Y, share)]}, name='Xen test pointer')
mouse = UInput({e.EV_KEY: [e.BTN_LEFT, e.BTN_RIGHT, e.BTN_MIDDLE],
                e.EV_REL: [e.REL_X, e.REL_Y, e.REL_WHEEL, e.REL_HWHEEL]}, name='Xen test mouse')
glass = UInput({e.EV_KEY: [e.BTN_TOUCH],
                e.EV_ABS: [(e.ABS_X, axis(width)), (e.ABS_Y, axis(height)),
                           (e.ABS_MT_SLOT, AbsInfo(0, 0, 9, 0, 0, 0)),
                           (e.ABS_MT_TRACKING_ID, AbsInfo(0, 0, 65535, 0, 0, 0)),
                           (e.ABS_MT_POSITION_X, axis(width)), (e.ABS_MT_POSITION_Y, axis(height))]},
               name='Xen test screen', input_props=[e.INPUT_PROP_DIRECT])
time.sleep(3)

middle = [int(width * (at + .5) / 4) for at in range(4)]
row = height // 2
near = False


def frame(device, *events):
    for kind, code, value in events:
        device.write(kind, code, value)
    device.syn()
    time.sleep(.02)


def move(x, y, *more):
    """The pen over a place. As it comes into reach it is beside it first, and out and in again: the kernel says no place
    that a device said last, and some desktops show no pointer for one that never moved."""
    global near
    if not near:
        near = True
        frame(pen, (e.EV_ABS, e.ABS_X, x - 1), (e.EV_ABS, e.ABS_Y, y), (e.EV_KEY, e.BTN_TOOL_PEN, 1))
        frame(pen, (e.EV_KEY, e.BTN_TOOL_PEN, 0))
        frame(pen, (e.EV_KEY, e.BTN_TOOL_PEN, 1))
    frame(pen, (e.EV_ABS, e.ABS_X, x), (e.EV_ABS, e.ABS_Y, y), *more)


def away():
    global near
    near = False
    frame(pen, (e.EV_KEY, e.BTN_TOOL_PEN, 0))


def click(x, y, button):
    move(x, y, (e.EV_KEY, button, 1))
    move(x, y, (e.EV_KEY, button, 0))


def under(x, y):
    """The desktop's own pointer brought to a place. The kernel does not say a place again that was said last."""
    at = lambda place, extent: round((place + .5) / extent * 65536)
    frame(pointer, (e.EV_ABS, e.ABS_X, at(x, width) ^ 1), (e.EV_ABS, e.ABS_Y, at(y, height) ^ 1))
    frame(pointer, (e.EV_ABS, e.ABS_X, at(x, width)), (e.EV_ABS, e.ABS_Y, at(y, height)))


def notch(value):
    frame(mouse, (e.EV_REL, e.REL_WHEEL, value))


def finger(slot, x, y, begins=None):
    events = [(e.EV_ABS, e.ABS_MT_SLOT, slot)]
    if begins is not None:
        events += [(e.EV_ABS, e.ABS_MT_TRACKING_ID, begins)]
    if begins != -1:
        events += [(e.EV_ABS, e.ABS_MT_POSITION_X, x), (e.EV_ABS, e.ABS_MT_POSITION_Y, y)]
        if slot == 0:
            events += [(e.EV_ABS, e.ABS_X, x), (e.EV_ABS, e.ABS_Y, y)]
    return events


def hover():
    say('the pen comes over the control and moves')
    move(middle[0], row)
    move(middle[0] + 20, row)
    say('the pen goes to the region that takes every button')
    move(middle[2], row)


def right():
    say('the right button of the pen on the control')
    click(middle[0], row, e.BTN_STYLUS)
    say('the right button of the pen on the region that takes every button')
    click(middle[2], row, e.BTN_STYLUS)
    say('the middle button of the pen there')
    click(middle[2], row, e.BTN_STYLUS2)


def double():
    say('the tip twice on the control')
    click(middle[0], row, e.BTN_TOUCH)
    click(middle[0], row, e.BTN_TOUCH)
    say('the tip twice on the region that takes every button')
    click(middle[2], row, e.BTN_TOUCH)
    click(middle[2], row, e.BTN_TOUCH)


def drag():
    say('the tip drags the list')
    move(middle[1], row, (e.EV_KEY, e.BTN_TOUCH, 1))
    for step in range(1, 6):
        move(middle[1], row - step * 12)
    move(middle[1], row - 60, (e.EV_KEY, e.BTN_TOUCH, 0))
    say('the tip drags the last part')
    move(middle[3], row, (e.EV_KEY, e.BTN_TOUCH, 1))
    for step in range(1, 4):
        move(middle[3], row - step * 12)
    move(middle[3], row - 36, (e.EV_KEY, e.BTN_TOUCH, 0))


def wheel():
    say('a notch of the mouse over the list, where the pen is')
    move(middle[1], row)
    under(middle[1], row)
    notch(-1)
    say('the tip presses the list, and the wheel turns without a move of the mouse')
    click(middle[1], row, e.BTN_TOUCH)
    notch(-1)
    say('the pen goes back to the control')
    move(middle[0], row)
    move(middle[0] + 2, row)


def leaves():
    say('the pen goes out of reach')
    move(middle[0], row)
    move(middle[0] + 3, row)
    away()


def touch():
    say('a finger taps the control')
    frame(glass, *finger(0, middle[0], row, 1), (e.EV_KEY, e.BTN_TOUCH, 1))
    frame(glass, *finger(0, 0, 0, -1), (e.EV_KEY, e.BTN_TOUCH, 0))
    say('a finger drags the list')
    frame(glass, *finger(0, middle[1], row, 2), (e.EV_KEY, e.BTN_TOUCH, 1))
    for step in range(1, 6):
        frame(glass, *finger(0, middle[1], row - step * 12))
    frame(glass, *finger(0, 0, 0, -1), (e.EV_KEY, e.BTN_TOUCH, 0))
    say('two fingers')
    frame(glass, *finger(0, middle[3] - 20, row, 3), (e.EV_KEY, e.BTN_TOUCH, 1))
    frame(glass, *finger(1, middle[3] + 20, row, 4))
    frame(glass, *finger(0, middle[3] - 60, row), *finger(1, middle[3] + 60, row))
    frame(glass, *finger(0, 0, 0, -1), *finger(1, 0, 0, -1), (e.EV_KEY, e.BTN_TOUCH, 0))


def carry():
    say('the tip carries from the last part to the control')
    move(middle[3], row)
    move(middle[3], row, (e.EV_KEY, e.BTN_TOUCH, 1))
    for step in range(1, 41):
        move(middle[3] - step * (middle[3] - middle[0]) // 40, row)
    time.sleep(.4)
    move(middle[0], row, (e.EV_KEY, e.BTN_TOUCH, 0))
    time.sleep(.4)
    say('the mouse carries from the last part to the control')
    away()
    under(middle[3], row)
    frame(pointer, (e.EV_KEY, e.BTN_LEFT, 1))
    for step in range(1, 41):
        under(middle[3] - step * (middle[3] - middle[0]) // 40, row)
    time.sleep(.4)
    frame(pointer, (e.EV_KEY, e.BTN_LEFT, 0))
    time.sleep(.4)
    say('a finger carries from the last part to the control')
    frame(glass, *finger(0, middle[3], row, 9), (e.EV_KEY, e.BTN_TOUCH, 1))
    for step in range(1, 41):
        frame(glass, *finger(0, middle[3] - step * (middle[3] - middle[0]) // 40, row))
    time.sleep(.4)
    frame(glass, *finger(0, 0, 0, -1), (e.EV_KEY, e.BTN_TOUCH, 0))
    time.sleep(.4)


for step in [carry] if carries else [hover, right, double, drag, wheel, leaves, touch]:
    step()
say('done')
time.sleep(.5)
