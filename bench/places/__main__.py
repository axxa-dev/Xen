"""See `trial.py`."""

import os
import sys
from pathlib import Path

# What it needs of GNOME and of X11 comes with the system's own Python, which is not always the first that is found.
SYSTEM = '/usr/bin/python3'
if sys.executable != SYSTEM and Path(SYSTEM).exists():
    os.execv(SYSTEM, [SYSTEM, '-B', *sys.argv])
sys.path[0] = str(Path(__file__).resolve().parents[1])

from places import trial  # noqa: E402

sys.exit(trial.main())
