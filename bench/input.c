// Only run on the private monitor created by bench/run.sh.
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/extensions/XTest.h>
#include <X11/keysym.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
static double now(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return t.tv_sec * 1000. + t.tv_nsec / 1e6;
}
static int compare(const void *a, const void *b) {
  double x = *(const double *)a, y = *(const double *)b;
  return (x > y) - (x < y);
}
static unsigned long pixel(Display *d, Window root, int x, int y) {
  XImage *i = XGetImage(d, root, x, y, 1, 1, AllPlanes, ZPixmap);
  if (!i)
    exit(4);
  unsigned long p = XGetPixel(i, 0, 0) & 0xffffff;
  XDestroyImage(i);
  return p;
}
enum { WARMUP = 20, SAMPLES = 200 };

static void await_color(Display *d, Window root, Window app, unsigned long color,
                        double deadline, int click) {
  unsigned long actual;
  const int grid = getenv("PULSE_GRID") != NULL;
  const int text = getenv("PULSE_TEXT") != NULL;
  const int spread = getenv("PULSE_SPREAD") != NULL;
  if (text + grid + spread > 1) {
    fprintf(stderr, "probe: PULSE_TEXT, PULSE_GRID and PULSE_SPREAD are mutually exclusive\n");
    exit(11);
  }
  const unsigned long adjacent = color == 0x203040 ? 0x20c060 : 0x203040;
  const struct {
    int x, y;
    unsigned long expected;
  } points[] = {
      {spread || text ? 840 : 437, spread ? 10 : text ? 330 : 322, color},
      {905, spread ? 710 : text ? 330 : 655, color},
      {spread ? 840 : 470, spread ? 330 : 322, spread ? 0x203040 : adjacent},
  };
  const int count = grid || spread ? 3 : 2;
  int i;
  do {
    for (i = 0; i < count; ++i) {
      actual = pixel(d, root, points[i].x, points[i].y);
      if (actual != points[i].expected)
        break;
    }
    if (i == count)
      return;
    usleep(200);
  } while (now() < deadline);
  // Query the monitor only after the deadline; never resample the failed color.
  int x, y;
  Window child;
  XTranslateCoordinates(d, root, root, points[i].x, points[i].y, &x, &y, &child);
  const char *target = child == app ? "window" : child == None ? "root" : "other";
  const char *phase = click == 0 ? "startup" : click <= WARMUP ? "warmup" : "sample";
  fprintf(stderr, "expected %06lx observed %06lx at %d,%d phase=%s step=%d target=%s\n",
          points[i].expected, actual, points[i].x, points[i].y, phase,
          click > WARMUP ? click - WARMUP : click, target);
  exit(3);
}
static void check_grid(Display *d, Window root) {
  const char *grid = getenv("PULSE_GRID");
  if (!grid)
    return;
  int dense = strcmp(grid, "cells") == 0;
  int width = dense ? 7 : 49, height = dense ? 10 : 36;
  XImage *image = XGetImage(d, root, 0, 0, 980, 720, AllPlanes, ZPixmap);
  if (!image)
    exit(4);
  for (int y = 0; y < 720 / height; y++)
    for (int x = 0; x < 980 / width; x++) {
      unsigned long value =
          XGetPixel(image, x * width + width / 2, y * height + height / 2) &
          0xffffff;
      if (value != ((x + y) % 2 ? 0x20c060 : 0x203040)) {
        fprintf(stderr, "bad cell %d,%d: %06lx\n", x, y, value);
        exit(14);
      }
    }
  XDestroyImage(image);
}
// The two backgrounds have identical red channels. Fingerprint only the red
// coverage so that changing a strip without changing the text cannot pass.
static unsigned long text_row(Display *d, Window root, int y) {
  XImage *image = XGetImage(d, root, 0, y, 760, 20, AllPlanes, ZPixmap);
  if (!image)
    exit(4);
  unsigned long hash = 5381, ink = 0;
  for (int row = 0; row < 20; row++)
    for (int x = 0; x < 760; x++) {
      unsigned long red = (XGetPixel(image, x, row) >> 16) & 255;
      ink += red > 192;
      hash = hash * 33 + red;
    }
  XDestroyImage(image);
  if (ink < 100) {
    fprintf(stderr, "missing glyphs at %d\n", y);
    exit(12);
  }
  return hash;
}
// Measure an opaque scanline of the moving thumb, away from the pointer.
static void motion(Display *d, Window root, int y, unsigned long color,
                   int stretch, int reverse) {
  double deadline = now() + 10000;
  int from = reverse ? 650 : 330, to = 980 - from;
  while (pixel(d, root, from, y) != color ||
         pixel(d, root, to, y) != 0x25384a) {
    if (now() > deadline)
      exit(8);
    usleep(10000);
  }
  XImage *initial = XGetImage(d, root, 0, y, 980, 1, AllPlanes, ZPixmap);
  if (!initial)
    exit(4);
  int resting_width = 0;
  for (int x = 0; x < 980; x++)
    resting_width += (XGetPixel(initial, x, 0) & 0xffffff) == color;
  XDestroyImage(initial);
  // The two antialiased edge pixels need not be fully opaque.
  if (resting_width < 304 || resting_width > 306)
    exit(10);
  XTestFakeMotionEvent(d, -1, 330, y - 30, 0);
  XTestFakeButtonEvent(d, 1, True, 0);
  XTestFakeButtonEvent(d, 1, False, 0);
  XFlush(d);
  int min = 980, max = 0, frames = 0, previous = -1;
  deadline = now() + 4000;
  while (now() < deadline) {
    XImage *line = XGetImage(d, root, 0, y, 980, 1, AllPlanes, ZPixmap);
    if (!line)
      exit(4);
    int width = 0;
    for (int x = 0; x < 980; x++)
      width += (XGetPixel(line, x, 0) & 0xffffff) == color;
    int done = (XGetPixel(line, to, 0) & 0xffffff) == color &&
               (XGetPixel(line, from, 0) & 0xffffff) == 0x25384a &&
               width == resting_width;
    XDestroyImage(line);
    if (width > 0 && width < min)
      min = width;
    if (width > max)
      max = width;
    if (width != previous) {
      frames++;
      previous = width;
    }
    if (done && frames >= 4 && (stretch ? max > 460 : min < 130)) {
      printf("%s %s widths=%d..%d changes=%d\n", stretch ? "stretch" : "squeeze",
             reverse ? "reverse" : "forward", min, max, frames);
      return;
    }
    usleep(3000);
  }
  fprintf(stderr, "motion failed: y=%d widths=%d..%d changes=%d last=%d\n", y,
          min, max, frames, previous);
  exit(9);
}
static double cpu_ms(clockid_t clock) {
  struct timespec t;
  if (clock_gettime(clock, &t))
    exit(6);
  return t.tv_sec * 1000. + t.tv_nsec / 1e6;
}
static void row_color(Display *d, Window root, int y, unsigned long expected,
                      int different) {
  double limit = now() + 3000;
  unsigned long value;
  do {
    value = pixel(d, root, 700, y);
    if ((value == expected) != different)
      return;
    usleep(3000);
  } while (now() < limit);
  fprintf(stderr, "row %d: expected %s %06lx, saw %06lx\n", y,
          different ? "not" : "", expected, value);
  exit(15);
}
static void key(Display *d, KeySym sym) {
  KeyCode code = XKeysymToKeycode(d, sym);
  if (!code) {
    fprintf(stderr, "expected keycode for keysym %lx, saw 0\n", sym);
    exit(16);
  }
  XTestFakeKeyEvent(d, code, True, 0);
  XTestFakeKeyEvent(d, code, False, 0);
  XFlush(d);
}
static void list_input(Display *d, Window root) {
  XTestFakeMotionEvent(d, -1, 520, 576, 0);
  XFlush(d);
  row_color(d, root, 576, 0x313d64, 0);
  XTestFakeButtonEvent(d, 5, True, 0);
  XTestFakeButtonEvent(d, 5, False, 0);
  XFlush(d);
  row_color(d, root, 576, 0x313d64, 1);
  key(d, XK_End);
  row_color(d, root, 662, 0x684636, 0);
  key(d, XK_Home);
  row_color(d, root, 576, 0x313d64, 0);
  XTestFakeMotionEvent(d, -1, 520, 666, 0);
  XTestFakeButtonEvent(d, 1, True, 0);
  XTestFakeMotionEvent(d, -1, 520, 614, 20);
  XTestFakeMotionEvent(d, -1, 520, 566, 20);
  XTestFakeButtonEvent(d, 1, False, 0);
  XFlush(d);
  row_color(d, root, 576, 0x182737, 0);
  for (int y = 560; y < 681; y++)
    if (pixel(d, root, 700, y) == 0x377b70)
      exit(17);
  XTestFakeMotionEvent(d, -1, 520, 576, 0);
  XTestFakeButtonEvent(d, 1, True, 0);
  XTestFakeButtonEvent(d, 1, False, 0);
  XFlush(d);
  row_color(d, root, 576, 0x377b70, 0);
  key(d, XK_Home);
  row_color(d, root, 576, 0x313d64, 0);
  row_color(d, root, 662, 0x377b70, 0);
  puts("wheel, End/Home, drag, release, hit after scroll: OK");
}
// Compare with the real row label and the independent selection indicator.
// Both patches exclude the cursor, animated tracks and window decoration.
static unsigned long list_patch(Display *d, Window root, int left, int top) {
  XImage *image = XGetImage(d, root, left, top, 140, 34, AllPlanes, ZPixmap);
  if (!image) {
    fprintf(stderr, "expected list patch at %d,%d, got no image\n", left, top);
    exit(4);
  }
  unsigned long hash = 5381;
  for (int y = 0; y < 34; y++)
    for (int x = 0; x < 140; x++)
      hash = hash * 33 + (XGetPixel(image, x, y) & 0xffffff);
  XDestroyImage(image);
  return hash;
}
static void tap(Display *d, int button) {
  XTestFakeButtonEvent(d, button, True, 0);
  XTestFakeButtonEvent(d, button, False, 0);
}
static void select_edge(Display *d, Window root, int end) {
  key(d, end ? XK_End : XK_Home);
  row_color(d, root, end ? 662 : 576, end ? 0x684636 : 0x313d64, 0);
  tap(d, 1);
  XFlush(d);
  row_color(d, root, 576, 0x377b70, 0);
  usleep(30000);
}

// Motion lab at 980x720. Sample above the cursor and inside the solid quads.
enum {
  GESTURE_STARTUP = 25,
  LANE_LEFT = 170, LANE_RIGHT = 458, SAMPLE_Y = 350,
  PRESS_X = 528, SCROLL_X = 626, SWIPE_X = 724,
  IDLE = 0x25384a, LOCKED = 0x182737, START = 0xf6d365, MOVE = 0x7ab8ff,
  END = 0x72e7be, CANCEL = 0xff7485, SWIPE_RIGHT = 0x216d64, SWIPE_LEFT = 0x644d91,
};

// Require the entire fill, its complement, both outer margins and the three
// event indicators in one frame. A clamped move must not paint past the lane.
static void gesture_frame(Display *d, Window root, const char *phase, int code,
                          int edge, unsigned long fill, unsigned long lane,
                          unsigned long swipe) {
  double deadline = now() + (code == GESTURE_STARTUP ? 30000 : 3000);
  int x;
  unsigned long expected = 0, seen = 0;
  do {
    XImage *line = XGetImage(d, root, 0, SAMPLE_Y, SWIPE_X + 1, 1, AllPlanes,
                             ZPixmap);
    if (!line) {
      fprintf(stderr, "%s: expected gesture scanline, got no image\n", phase);
      exit(24);
    }
    for (x = LANE_LEFT - 4; x <= SWIPE_X; x++) {
      if (x == PRESS_X || x == SCROLL_X)
        expected = IDLE;
      else if (x == SWIPE_X)
        expected = swipe;
      else if (x >= LANE_RIGHT + 4)
        continue;
      else if (x < LANE_LEFT || x >= LANE_RIGHT)
        expected = 0x101923;
      else
        expected = x < edge ? fill : lane;
      seen = XGetPixel(line, x, 0) & 0xffffff;
      if (seen != expected)
        break;
    }
    XDestroyImage(line);
    if (x > SWIPE_X)
      return;
    usleep(400);
  } while (now() < deadline);
  const char *part = x == PRESS_X    ? "Press"
                     : x == SCROLL_X ? "Scroll"
                     : x == SWIPE_X  ? "Swipe"
                                     : "lane";
  fprintf(stderr, "%s [%d] %s edge=%d: expected %06lx at %d,%d, saw %06lx\n",
          phase, code, part, edge, expected, x, SAMPLE_Y, seen);
  exit(code);
}

static void unchanged_list(Display *d, Window root, const char *phase, int code,
                           unsigned long row, unsigned long header) {
  unsigned long actual = list_patch(d, root, 180, 559);
  if (actual != row) {
    fprintf(stderr, "%s: expected row hash %lx, saw %lx\n", phase, row, actual);
    exit(code);
  }
  actual = list_patch(d, root, 670, 69);
  if (actual != header) {
    fprintf(stderr, "%s: expected selection hash %lx, saw %lx\n", phase, header,
            actual);
    exit(code + 1);
  }
}

static void start_drag(Display *d, Window root, int code) {
  XTestFakeMotionEvent(d, -1, 226, 364, 0);
  XTestFakeButtonEvent(d, 1, True, 0);
  XFlush(d);
  gesture_frame(d, root, "Start", code, 226, START, IDLE, IDLE);
}

static void drag_probe(Display *d, Window root, Window app) {
  gesture_frame(d, root, "startup", GESTURE_STARTUP, LANE_LEFT, IDLE, IDLE, IDLE);
  unsigned long row = list_patch(d, root, 180, 559);
  unsigned long header = list_patch(d, root, 670, 69);
  start_drag(d, root, 26);
  // Cross both ends, traverse the list outside the track, then return to the
  // exact press point: a broken capture must not turn this into a click.
  const int path[][2] = {
      {250, 364}, {274, 364}, {298, 364}, {322, 364}, {346, 364},
      {370, 364}, {394, 364}, {418, 364}, {442, 364}, {500, 364},
      {420, 576}, {380, 596}, {340, 616}, {300, 636}, {260, 656},
      {220, 620}, {180, 570}, {120, 570}, {280, 364}, {226, 364},
  };
  enum { MOVES = sizeof(path) / sizeof(path[0]) };
  double samples[MOVES];
  for (int i = 0; i < MOVES; i++) {
    double start = now();
    XTestFakeMotionEvent(d, -1, path[i][0], path[i][1], 0);
    XFlush(d);
    gesture_frame(d, root, "Move", 27 + i, path[i][0], MOVE, IDLE, IDLE);
    samples[i] = now() - start;
  }
  XTestFakeButtonEvent(d, 1, False, 0);
  XFlush(d);
  gesture_frame(d, root, "End", 47, 226, END, IDLE, IDLE);
  unchanged_list(d, root, "End", 48, row, header);
  qsort(samples, MOVES, sizeof(double), compare);
  printf("captured drag: Start/Move/clamp/outside/End, no press or scroll: OK "
         "moves=%d input-to-pixel p50=%.3fms p95=%.3fms\n",
         MOVES, samples[MOVES / 2 - 1], samples[MOVES * 95 / 100 - 1]);

  for (int focus = 0; focus < 2; focus++) {
    const char *reason = focus ? "focus loss" : "target removal";
    int code = 50 + focus * 6;
    start_drag(d, root, code);
    XTestFakeMotionEvent(d, -1, 360, 364, 0);
    XFlush(d);
    gesture_frame(d, root, "Move before Cancel", code + 1, 360, MOVE, IDLE, IDLE);
    if (focus) {
      XSetInputFocus(d, root, RevertToParent, CurrentTime);
      XFlush(d);
    } else {
      key(d, XK_Escape);
    }
    gesture_frame(d, root, reason, code + 2, 360, CANCEL, focus ? IDLE : LOCKED,
                  IDLE);
    XTestFakeMotionEvent(d, -1, 226, 364, 0);
    XTestFakeButtonEvent(d, 1, False, 0);
    if (focus) {
      // Focusing the X11 compositor alone need not refocus its Wayland
      // client. Click the empty gap between the lane and the indicators.
      XSetInputFocus(d, app, RevertToParent, CurrentTime);
      XTestFakeMotionEvent(d, -1, 490, 364, 0);
      tap(d, 1);
    }
    // Escape changes the lane background. Waiting for that change fences the
    // release, so a stale pre-release Cancel frame cannot pass this assertion.
    key(d, XK_Escape);
    gesture_frame(d, root, "release after Cancel", code + 3, 360, CANCEL,
                  focus ? LOCKED : IDLE, IDLE);
    unchanged_list(d, root, reason, code + 4, row, header);
    printf("cancel (%s): Start/Move/Cancel, subsequent move/release ignored: OK\n",
           reason);
  }

  for (int left = 0; left < 2; left++) {
    const char *direction = left ? "left" : "right";
    int code = 62 + left * 3;
    XTestFakeMotionEvent(d, -1, left ? 700 : 420, 576, 0);
    XTestFakeButtonEvent(d, 1, True, 0);
    XTestFakeMotionEvent(d, -1, 560, 576, 0);
    XTestFakeMotionEvent(d, -1, left ? 420 : 700, 576, 0);
    XTestFakeButtonEvent(d, 1, False, 0);
    XFlush(d);
    gesture_frame(d, root, direction, code, 360, CANCEL, LOCKED,
                  left ? SWIPE_LEFT : SWIPE_RIGHT);
    unchanged_list(d, root, direction, code + 1, row, header);
    printf("swipe %s (dx%s0): no scroll or row selection: OK\n", direction,
           left ? "<" : ">");
  }

  // Positive controls must run last: pre-lit latches would hide an unwanted
  // activation or scroll above. The pointer is still over the first row.
  for (int wheel = 0; wheel < 2; wheel++) {
    tap(d, wheel ? 5 : 1);
    XFlush(d);
    double deadline = now() + 3000;
    unsigned long active = 0x377b70, expected = wheel ? active : IDLE;
    for (;;) {
      unsigned long press = pixel(d, root, PRESS_X, SAMPLE_Y);
      unsigned long scroll = pixel(d, root, SCROLL_X, SAMPLE_Y);
      if (press == active && scroll == expected)
        break;
      if (now() > deadline) {
        fprintf(stderr, "%s control: expected Press=%06lx Scroll=%06lx, "
                        "saw %06lx %06lx\n",
                wheel ? "wheel" : "click", active, expected, press, scroll);
        exit(68 + wheel);
      }
      usleep(400);
    }
  }
  puts("indicator controls: row click lit Press, wheel also lit Scroll: OK");
}

static void scroll_probe(Display *d, Window root, clockid_t clock) {
  XTestFakeMotionEvent(d, -1, 785, 576, 0);
  XFlush(d);
  row_color(d, root, 576, 0x313d64, 0);
  double single[48], samples[2][20], cpu[2] = {0};
  for (int end = 0; end < 2; end++) {
    select_edge(d, root, end);
    int forward = end ? 4 : 5;
    unsigned long edge = list_patch(d, root, 670, 69);
    unsigned long seen[24], row = list_patch(d, root, 180, 559);
    for (int i = 0; i < 24; i++) {
      double start = now();
      tap(d, forward);
      XFlush(d);
      unsigned long previous = row;
      do {
        usleep(400);
        row = list_patch(d, root, 180, 559);
        if (now() - start > 3000) {
          fprintf(stderr, "wheel stuck at edge=%d step=%d\n", end, i);
          exit(18);
        }
      } while (row == previous);
      single[end * 24 + i] = now() - start;
      for (int j = 0; j < i; j++)
        if (seen[j] == row) {
          fprintf(stderr, "repeated row at edge=%d step=%d\n", end, i);
          exit(19);
        }
      seen[i] = row;
      usleep(15000 + (i % 7) * 1000);
    }
    tap(d, 1);
    XFlush(d);
    row_color(d, root, 576, 0x377b70, 0);
    unsigned long selected = list_patch(d, root, 180, 559);
    unsigned long header = list_patch(d, root, 670, 69);
    if (row == selected || header == edge) {
      fprintf(stderr, "selection did not change at edge=%d\n", end);
      exit(20);
    }
    for (int click = 0; click < 2; click++) {
      for (int i = -1; i < 10; i++) {
        select_edge(d, root, end);
        if (list_patch(d, root, 670, 69) != edge) {
          fprintf(stderr, "selection not reset at edge=%d\n", end);
          exit(21);
        }
        double active = cpu_ms(clock), start = now();
        // Four notches against the edge, then +12, -8, +20. Summing the
        // deltas before clamping would stop four rows short of the reference.
        int back = end ? 5 : 4;
        for (int k = 0; k < 44; k++)
          tap(d, k < 4 || (k >= 16 && k < 24) ? back : forward);
        if (click)
          tap(d, 1);
        XFlush(d);
        while (list_patch(d, root, 180, 559) != (click ? selected : row)) {
          if (now() - start > 3000) {
            fprintf(stderr, "wrong scroll result: edge=%d click=%d sample=%d\n",
                    end, click, i);
            exit(22);
          }
          usleep(400);
        }
        if (i >= 0) {
          samples[click][end * 10 + i] = now() - start;
          cpu[click] += cpu_ms(clock) - active;
        }
        if (!click) {
          tap(d, 1);
          XFlush(d);
        }
        row_color(d, root, 576, 0x377b70, 0);
        if (list_patch(d, root, 180, 559) != selected ||
            list_patch(d, root, 670, 69) != header) {
          fprintf(stderr, "wrong selection: edge=%d click=%d sample=%d\n", end,
                  click, i);
          exit(23);
        }
      }
    }
  }
  qsort(single, 48, sizeof(double), compare);
  printf("single-wheel n=48 p50=%.3fms p95=%.3fms\n", single[23], single[45]);
  for (int click = 0; click < 2; click++) {
    qsort(samples[click], 20, sizeof(double), compare);
    printf("burst immediate-click=%d n=20 p50=%.3fms p95=%.3fms cpu=%.3fms\n",
           click, samples[click][9], samples[click][18], cpu[click]);
  }
}

// Gallery Layout at 980x720, 1:1, no decorations. Left column x=80..464:
// three 128-wide tabs at y=186..234, switch (396,270,68,36), slider
// y=377..401, field y=481..529, review y=600..652. Presets start at
// (516,186), 384x64 per row; the pin button is at (700,62,200,48).
// The panel (306,216,368,288) covers the switch with an empty strip.
enum {
  KIT_COUNT = 10, KIT_SURFACE = 0x111827, KIT_CONTROL = 0x26354a,
  KIT_HOVER = 0x33465f, KIT_TEXT = 0xf2f6ff, KIT_ACCENT = 0x69e1c4,
  KIT_KNOB = 0x0b2f2c, KIT_FOCUS = 0xf7cb75,
  KIT_SWITCH_X = 430, KIT_SWITCH_Y = 288, KIT_TRACK_Y = 389
};

static void kit_click(Display *d, int x, int y) {
  XTestFakeMotionEvent(d, -1, x, y, 0);
  tap(d, 1);
  XTestFakeMotionEvent(d, -1, 950, 680, 0);
  XFlush(d);
}

static void kit_color(Display *d, Window root, const char *piece, int code,
                      int x, int y, unsigned long expected) {
  double deadline = now() + (code == 70 ? 30000 : 3000);
  unsigned long seen;
  do {
    seen = pixel(d, root, x, y);
    if (seen == expected)
      return;
    usleep(1000);
  } while (now() < deadline);
  fprintf(stderr, "%s: FAIL [%d] at %d,%d expected %06lx, saw %06lx\n",
          piece, code, x, y, expected, seen);
  exit(code);
}

// Measure four letters' worth of ink across the two rasterization paths.
// Both the empty caret at x=92 and the caret after five m's are outside;
// the focus border and pointer are outside too.
static int kit_ink(Display *d, Window root) {
  XImage *image = XGetImage(d, root, 98, 490, 60, 30, AllPlanes, ZPixmap);
  if (!image)
    exit(4);
  int ink = 0;
  for (int y = 0; y < 30; y++)
    for (int x = 0; x < 60; x++)
      ink += ((XGetPixel(image, x, y) >> 16) & 255) > 180;
  XDestroyImage(image);
  return ink;
}

static void kit_piece(Display *d, Window root, const char *name) {
  if (!strcmp(name, "button")) {
    kit_color(d, root, name, 70, 728, 86, KIT_CONTROL);
    kit_click(d, 800, 86);
    kit_color(d, root, name, 71, 728, 86, KIT_ACCENT);
  } else if (!strcmp(name, "switch")) {
    kit_color(d, root, name, 72, 414, KIT_SWITCH_Y, KIT_TEXT);
    kit_color(d, root, name, 73, 446, KIT_SWITCH_Y, KIT_CONTROL);
    kit_click(d, KIT_SWITCH_X, KIT_SWITCH_Y);
    kit_color(d, root, name, 74, 446, KIT_SWITCH_Y, KIT_KNOB);
    kit_color(d, root, name, 75, 414, KIT_SWITCH_Y, KIT_ACCENT);
  } else if (!strcmp(name, "slider")) {
    kit_color(d, root, name, 76, 150, KIT_TRACK_Y, KIT_ACCENT);
    kit_color(d, root, name, 77, 300, KIT_TRACK_Y, KIT_CONTROL);
    XTestFakeMotionEvent(d, -1, 128, KIT_TRACK_Y, 0);
    XTestFakeButtonEvent(d, 1, True, 0);
    XFlush(d);
    kit_color(d, root, name, 78, 150, KIT_TRACK_Y, KIT_CONTROL);
    XTestFakeMotionEvent(d, -1, 368, KIT_TRACK_Y, 0);
    XFlush(d);
    kit_color(d, root, name, 79, 300, KIT_TRACK_Y, KIT_ACCENT);
    XTestFakeMotionEvent(d, -1, 368, 436, 0);
    XTestFakeButtonEvent(d, 1, False, 0);
    // Hover on another target fences the release. A stale Move frame cannot
    // pass; a leaked capture would follow the pointer back to the tabs.
    XTestFakeMotionEvent(d, -1, 272, 210, 0);
    XFlush(d);
    kit_color(d, root, name, 80, 222, 210, KIT_HOVER);
    kit_color(d, root, name, 81, 364, KIT_TRACK_Y, KIT_ACCENT);
    kit_color(d, root, name, 82, 372, KIT_TRACK_Y, KIT_CONTROL);
  } else if (!strcmp(name, "tabs")) {
    kit_color(d, root, name, 83, 96, 210, KIT_ACCENT);
    kit_click(d, 272, 210);
    kit_color(d, root, name, 84, 222, 210, KIT_ACCENT);
    kit_color(d, root, name, 85, 96, 210, KIT_CONTROL);
  } else if (!strcmp(name, "text field")) {
    kit_click(d, 180, 504);
    kit_color(d, root, name, 86, 148, 482, KIT_FOCUS);
    if (kit_ink(d, root)) {
      fprintf(stderr, "%s: FAIL ink before typing\n", name);
      exit(87);
    }
    for (int i = 0; i < 5; i++)
      key(d, XK_m);
    double deadline = now() + 3000;
    int ink;
    while ((ink = kit_ink(d, root)) < 80) {
      if (now() > deadline) {
        fprintf(stderr, "%s: FAIL expected glyph ink, saw %d pixels\n", name, ink);
        exit(88);
      }
      usleep(1000);
    }
    key(d, XK_Return);
    kit_color(d, root, name, 89, 148, 482, KIT_CONTROL);
    if (kit_ink(d, root) < 80) {
      fprintf(stderr, "%s: FAIL glyph ink lost after submission\n", name);
      exit(105);
    }
  } else if (!strcmp(name, "list")) {
    kit_color(d, root, name, 90, 530, 218, KIT_ACCENT);
    kit_click(d, 700, 346);
    kit_color(d, root, name, 91, 530, 346, KIT_ACCENT);
    kit_color(d, root, name, 92, 530, 218, KIT_CONTROL);
    // kit_click parked the pointer outside. The shortcuts strip also scrolls,
    // so Home and End need a hovered region. Stay off the sampled row.
    XTestFakeMotionEvent(d, -1, 700, 218, 0);
    XFlush(d);
    key(d, XK_End);
    kit_color(d, root, name, 93, 530, 346, KIT_CONTROL);
    key(d, XK_Home);
    kit_color(d, root, name, 94, 530, 346, KIT_ACCENT);
  } else if (!strcmp(name, "dialog")) {
    kit_click(d, 272, 626);
    kit_color(d, root, name, 95, 446, KIT_SWITCH_Y, KIT_SURFACE);
    kit_click(d, KIT_SWITCH_X, KIT_SWITCH_Y);
    // Observe a subsequent modal hover before checking the panel survived.
    XTestFakeMotionEvent(d, -1, 490, 446, 0);
    XFlush(d);
    kit_color(d, root, name, 96, 360, 446, KIT_HOVER);
    kit_color(d, root, name, 97, 446, KIT_SWITCH_Y, KIT_SURFACE);
    kit_click(d, 272, 626);
    kit_color(d, root, name, 98, 446, KIT_SWITCH_Y, KIT_KNOB);
    kit_click(d, KIT_SWITCH_X, KIT_SWITCH_Y);
    kit_color(d, root, name, 99, 414, KIT_SWITCH_Y, KIT_TEXT);
  } else if (!strcmp(name, "segments")) {
    // Sample both seats away from the words: the marker must cross the gap.
    kit_color(d, root, name, 106, 238, 684, KIT_ACCENT);
    kit_color(d, root, name, 107, 112, 684, KIT_CONTROL);
    kit_click(d, 146, 684);
    kit_color(d, root, name, 108, 112, 684, KIT_ACCENT);
    kit_color(d, root, name, 109, 238, 684, KIT_CONTROL);
  } else if (!strcmp(name, "pull switch")) {
    // The free seat is gripped, then uncovered; the full body stays on the right.
    kit_color(d, root, name, 110, 612, 670, KIT_CONTROL);
    kit_color(d, root, name, 111, 844, 684, KIT_ACCENT);
    kit_click(d, 612, 684);
    kit_color(d, root, name, 112, 612, 670, KIT_ACCENT);
    kit_color(d, root, name, 113, 612, 670, KIT_CONTROL);
    kit_color(d, root, name, 114, 844, 684, KIT_ACCENT);
  } else if (!strcmp(name, "scrollbar")) {
    // Drag from the leading thumb to the end and check the captured colour
    // before release. Then jump along the independent horizontal track.
    kit_color(d, root, name, 115, 916, 220, 0xa8bad0);
    XTestFakeMotionEvent(d, -1, 916, 220, 0);
    XFlush(d);
    kit_color(d, root, name, 116, 916, 250, 0x8febd4);
    XTestFakeButtonEvent(d, 1, True, 0);
    XTestFakeMotionEvent(d, -1, 916, 545, 0);
    XFlush(d);
    kit_color(d, root, name, 117, 916, 515, 0x4cc4a8);
    kit_color(d, root, name, 118, 916, 220, KIT_CONTROL);
    XTestFakeButtonEvent(d, 1, False, 0);
    kit_click(d, 890, 155);
    kit_color(d, root, name, 119, 890, 155, 0xa8bad0);
    kit_color(d, root, name, 120, 526, 155, KIT_CONTROL);
  } else {
    fprintf(stderr, "%s: FAIL missing script\n", name);
    exit(100);
  }
}

static void kit_probe(Display *d, Window root) {
  FILE *inventory = fopen("kit/examples/gallery/pieces.txt", "r");
  if (!inventory) {
    fprintf(stderr, "demo: FAIL missing inventory\n");
    exit(101);
  }
  char pieces[KIT_COUNT][32], line[32];
  int completed = 0;
  while (fgets(line, sizeof(line), inventory)) {
    line[strcspn(line, "\r\n")] = 0;
    for (int i = 0; i < completed; i++)
      if (!strcmp(line, pieces[i])) {
        fprintf(stderr, "%s: FAIL duplicate inventory entry\n", line);
        exit(102);
      }
    if (completed == KIT_COUNT) {
      fprintf(stderr, "%s: FAIL unexpected inventory entry\n", line);
      exit(103);
    }
    kit_piece(d, root, line);
    strcpy(pieces[completed++], line);
    printf("%s: OK\n", line);
    fflush(stdout);
  }
  int failed = ferror(inventory) || completed != KIT_COUNT;
  fclose(inventory);
  printf("demo: %d/%d pieces\n", completed, KIT_COUNT);
  if (failed)
    exit(104);
}

int main(int argc, char **argv) {
  clockid_t clock;
  if (argc != 2 || clock_getcpuclockid(atoi(argv[1]), &clock))
    return 6;
  Display *d = XOpenDisplay(NULL);
  if (!d)
    return 1;
  Window root = DefaultRootWindow(d);
  double deadline = now() + 30000;
  Window app = None;
  while (!app && now() < deadline) {
    Window r, parent, *children = NULL;
    unsigned n = 0;
    XQueryTree(d, root, &r, &parent, &children, &n);
    for (unsigned j = 0; j < n; j++) {
      XWindowAttributes a;
      XGetWindowAttributes(d, children[j], &a);
      if (a.map_state == IsViewable && a.width > 200 && a.height > 200)
        app = children[j];
    }
    if (children)
      XFree(children);
    usleep(10000);
  }
  if (!app)
    return 2;
  XMoveResizeWindow(d, app, 0, 0, 980, 720);
  XSetInputFocus(d, app, RevertToParent, CurrentTime);
  // Keep the compositor's arrow clear of all the sampled cell centres.
  XTestFakeMotionEvent(d, -1, 979, 719, 0);
  XSync(d, False);
  if (getenv("DRAG_PROBE")) {
    drag_probe(d, root, app);
    XCloseDisplay(d);
    return 0;
  }
  if (getenv("SCROLL_PROBE")) {
    scroll_probe(d, root, clock);
    XCloseDisplay(d);
    return 0;
  }
  if (getenv("MOTION_PROBE")) {
    for (int reverse = 0; reverse < 2; reverse++) {
      motion(d, root, 252, 0x72e7be, 0, reverse);
      motion(d, root, 468, 0xfbb878, 1, reverse);
    }
    list_input(d, root);
    usleep(200000);
    double before = cpu_ms(clock);
    usleep(1000000);
    printf("idle after animations=%.3f ms/s\n", cpu_ms(clock) - before);
    XCloseDisplay(d);
    return 0;
  }
  const char *kit = getenv("KIT_PROBE");
  if (kit && !strcmp(kit, "1")) {
    kit_probe(d, root);
    XCloseDisplay(d);
    return 0;
  }
  await_color(d, root, app, 0x203040, deadline, 0);
  usleep(500000);
  double idle = cpu_ms(clock);
  usleep(1000000);
  idle = cpu_ms(clock) - idle;
  double active = 0;
  XWindowAttributes a;
  XGetWindowAttributes(d, app, &a);
  if (a.width != 980 || a.height != 720)
    return 5;
  const int text = getenv("PULSE_TEXT") != NULL;
  const int spread = getenv("PULSE_SPREAD") != NULL;
  unsigned long original = text || spread ? text_row(d, root, 320) : 0;
  unsigned long stable = text ? text_row(d, root, 280) : 0;
  double samples[SAMPLES];
  for (int i = 0; i < WARMUP + SAMPLES; i++) {
    if (i == WARMUP) {
      check_grid(d, root);
      active = cpu_ms(clock);
    }
    double start = now();
    XTestFakeButtonEvent(d, 1, True, 0);
    XTestFakeButtonEvent(d, 1, False, 0);
    XFlush(d);
    await_color(d, root, app, i % 2 ? 0x203040 : 0x20c060, start + 2000, i + 1);
    double elapsed = now() - start;
    const int edge = i < 2 || i >= WARMUP + SAMPLES - 2;
    if (text && edge) {
      int restored = text_row(d, root, 320) == original;
      if (restored != i % 2 || text_row(d, root, 280) != stable) {
        fprintf(stderr, "stale text or unrelated change after click %d\n", i);
        return 13;
      }
    }
    if (spread && edge && text_row(d, root, 320) != original) {
      fprintf(stderr, "middle glyphs changed after click %d\n", i);
      return 14;
    }
    if (i >= WARMUP)
      samples[i - WARMUP] = elapsed;
    usleep(4000 + (i % 7) * 1000);
  }
  active = cpu_ms(clock) - active;
  check_grid(d, root);
  char path[80];
  snprintf(path, sizeof path, "/proc/%d/statm", atoi(argv[1]));
  FILE *stat = fopen(path, "r");
  long rss;
  if (!stat || fscanf(stat, "%*d %ld", &rss) != 1)
    return 7;
  fclose(stat);
  printf("cpu=%.3fms rss=%.2fMiB idle=%.3fms\n", active,
         rss * sysconf(_SC_PAGESIZE) / 1048576., idle);
  qsort(samples, SAMPLES, sizeof(double), compare);
  printf("980x720 input-to-X11-pixels n=%d warmup=%d p50=%.3fms p95=%.3fms\n",
         SAMPLES, WARMUP, samples[SAMPLES / 2 - 1], samples[SAMPLES * 95 / 100 - 1]);
  XCloseDisplay(d);
}
