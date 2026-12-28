"""A private X server and nothing else, driven through XTEST: no compositor and no window manager, so every window stands
where it asks to and nobody but this program moves it."""

from contextlib import contextmanager

from Xlib import X

from . import SCREEN, Place, environment, private
from .nested import XTest, xvfb


class Bare(XTest):
    """The hand of a server with no compositor, which can also move a window as a window manager would."""

    def covered(self):
        return True

    def windows(self):
        """The windows on the screen by their names, the lowest first."""
        name, text = self.x.intern_atom('_NET_WM_NAME'), self.x.intern_atom('UTF8_STRING')
        for window in self.x.screen().root.query_tree().children:
            said = window.get_full_property(name, text)
            if said and window.get_attributes().map_state == X.IsViewable:
                yield said.value.decode(), window

    def stand(self, called, x, y):
        """Puts the window `called` with its corner there, over all others."""
        for name, window in self.windows():
            if name == called:
                window.configure(x=x, y=y, stack_mode=X.Above)
                window.set_input_focus(X.RevertToParent, X.CurrentTime)
        self.x.sync()


@contextmanager
def place(logs, screen=SCREEN):
    with private() as run, xvfb(run, logs, screen) as (name, auth):
        hand = Bare(name, auth, None, screen)
        env = environment(run, DISPLAY=name, XAUTHORITY=auth)
        opened = Place('X11', env, logs, hand, hand.picture, hand.watch, screen)
        opened.stand = hand.stand
        yield opened
