#!/usr/bin/env python3
"""Capture the agy screenshots for purrtex on a clean desktop.

    utils/screenshot-agy.py combined CONVERSATION [SECOND]   three Kitty windows and one of Ghostty
    utils/screenshot-agy.py kitty CONVERSATION               Kitty only
    utils/screenshot-agy.py ghostty CONVERSATION             Ghostty only
    utils/screenshot-agy.py compare CONVERSATION [SECOND]    Kitty on the left, Ghostty on the right

CONVERSATION is the UUID of a saved agy conversation. For compare and combined, SECOND is an optional
forked conversation UUID; if omitted, the script forks CONVERSATION before hiding other apps. Pictures
go to purrtex/screenshots/agy-*.png. All open apps are hidden during the capture and come back at the
end. Leave the keyboard and mouse alone while the windows are arranged. The app running this script
needs permission for screen recording.
"""
import fcntl
import glob
import os
import pty
import re
import select
import shlex
import signal
import subprocess
import sys
import tempfile
import termios
import time
import tty
from uuid import UUID

HOME = os.environ['HOME']
REPO = os.environ.get('DOTFILES_MACOS', f'{HOME}/dotfiles_macos')
UTILS = os.path.join(REPO, 'utils')
PURRTEX_REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WALLPAPER = f'{REPO}/wallpaper/mandelbrot_set_7680x4320.png'
KITTY = '/Applications/kitty.app/Contents/MacOS/kitty'
PURRTEX = f'{PURRTEX_REPO}/target/release/purrtex'
PICTURES = f'{PURRTEX_REPO}/screenshots'
GAP = 10  # points between the windows
CELL = 6.5, 14.5  # points, for the font size 11 in Ghostty, which takes its window size in cells

# The windows get these variables only, and none of the program that runs the script.
ENV = {name: os.environ[name] for name in ('HOME', 'USER', 'TMPDIR')}
ENV.update(LOGNAME=ENV['USER'], SHELL='/bin/zsh', LANG='en_US.UTF-8',
           PATH=f'{HOME}/.local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin')

windows = []


class Window:
    """A Kitty window, placed and sized in points."""

    def __init__(self, x, y, width, height, *command, title=None, folder=REPO):
        self.socket = f'{sockets}/{len(windows)}'
        options = {'remember_window_size': 'no', 'initial_window_width': width, 'initial_window_height': height,
                   'font_size': 11, 'allow_remote_control': 'yes', 'inactive_text_alpha': 1, 'scrollbar': 'never',
                   'window_padding_width': '10 8'}  # the border takes 2 on each side, and a formula of Codex must not wrap
        line = [KITTY, '--position', f'{x}x{y}', '--listen-on', f'unix:{self.socket}', '-d', folder]
        for name, value in options.items():
            line += ['-o', f'{name}={value}']
        if title:
            line += ['--title', title, '-o', f'window_title_template={title}']
        self.process = subprocess.Popen(line + list(command), env=ENV, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        windows.append(self)
        time.sleep(0.8)

    def control(self, *command, text=None):
        socket = glob.glob(self.socket + '*')[0]  # Kitty appends its process number
        return subprocess.run([KITTY, '@', '--to', f'unix:{socket}', *command], input=text, text=True, capture_output=True)

    def enter(self, line, wait=1.0):
        self.control('send-text', '--stdin', text=f' {line}\r')  # the space keeps the line out of the history
        time.sleep(wait)

    def type(self, text):
        self.control('send-text', '--stdin', text=text)

    def process_number(self):
        return str(self.process.pid)

    def close(self):
        self.process.terminate()


class Ghostty(Window):
    """The same for Ghostty, which has no remote control: this script runs again inside and types what it is sent."""

    def __init__(self, x, y, width, height, *command, title=None, folder=REPO):
        self.socket = f'{sockets}/{len(windows)}'
        os.mkfifo(self.socket)
        script = self.socket + '.sh'
        # Without a title bar Ghostty shows the title that this script of the dotfiles sends to its shader.
        name = f'{shlex.quote(REPO)}/ghostty/title.zsh {shlex.quote(title)}\n' if title else ''
        with open(script, 'w') as file:
            inside = [sys.executable, os.path.abspath(__file__), 'type', self.socket, *(command or ('/bin/zsh', '-il'))]
            file.write(f'#!/bin/zsh\ncd {shlex.quote(folder)}\n{name}exec {shlex.join(inside)}\n')
        os.chmod(script, 0o755)
        # Ghostty adds the padding twice to the size of a new window. The rest of the space goes into the padding.
        columns, right = divmod(width - 40, CELL[0])
        rows, bottom = divmod(height - 80, CELL[1])
        options = {'font-size': 11, 'window-width': int(columns), 'window-height': int(rows),
                   'window-padding-x': f'10,{10 + int(right / 2)}', 'window-padding-y': f'30,{10 + int(bottom / 2)}',
                   'window-position-x': x - area[0], 'window-position-y': y - area[1],  # from the corner of the free area
                   'window-save-state': 'never', 'quit-after-last-window-closed': 'true',
                   'auto-update': 'off', 'scrollbar': 'never', 'title': title or 'zsh'}
        line = ['open', '-na', 'Ghostty.app', '--args', *(f'--{name}={value}' for name, value in options.items()), '-e', script]
        subprocess.run(line, env=ENV, check=True)
        windows.append(self)
        time.sleep(0.8)

    def control(self, *command, text=None):
        pass

    def type(self, text):
        with open(self.socket, 'w') as file:
            file.write(text)

    def enter(self, line, wait=1.0):
        self.type(f' {line}\r')
        time.sleep(wait)

    def process_number(self):
        found = subprocess.run(['pgrep', '-f', f'MacOS/ghostty .*{self.socket}.sh'], capture_output=True, text=True)
        return found.stdout.strip()

    def close(self):
        if number := self.process_number():
            os.kill(int(number), signal.SIGTERM)


def type_into(socket, *command):
    """Run a command in a terminal of its own, show it here and type the text that arrives in the named pipe."""
    child, terminal = pty.fork()
    if child == 0:
        time.sleep(0.1)  # until the size is set
        os.execvp(command[0], command)

    def resize(*_):
        fcntl.ioctl(terminal, termios.TIOCSWINSZ, fcntl.ioctl(0, termios.TIOCGWINSZ, bytes(8)))

    resize()
    signal.signal(signal.SIGWINCH, resize)
    tty.setraw(0)
    typed = os.open(socket, os.O_RDWR)  # also open for writing, so that it never ends
    while True:
        for source in select.select([0, terminal, typed], [], [])[0]:
            try:
                data = os.read(source, 65536)
            except OSError:
                return
            target = 1 if source == terminal else terminal
            while data:
                data = data[os.write(target, data):]


def output(command):
    """Run a command and keep its output in the window, without a prompt or a cursor."""
    return '/bin/sh', '-c', f'sleep 1; {command}; printf "\\033[?25l"; exec sleep 60'


def agy(kind, x, y, width, height, conversation, name=''):
    return kind(x, y, width, height, PURRTEX, 'agy', '--resume', conversation,
                title=name + 'purrtex agy', folder=PURRTEX_REPO)


def wait_ready(session, timeout=30):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        screen = session.control('get-text')
        if screen and '\U0010eeee' in screen.stdout:
            return
        time.sleep(0.3)
    sys.exit('No typeset equation is visible in the agy pane.')


def dismiss_banners(session):
    """Dismiss any startup announcement banner in a Kitty agy pane without triggering rewind."""
    if isinstance(session, Ghostty):
        return
    for _ in range(3):
        screen = session.control('get-text')
        if not screen or 'esc to dismiss' not in screen.stdout.lower():
            return
        session.type('\x1b')
        time.sleep(0.5)


def conversation_ids():
    out = subprocess.run(['agy', 'conversations', 'list', '--limit', '0'],
                         env=ENV, capture_output=True, text=True, check=True).stdout
    return set(re.findall(r'^([0-9a-f-]{36})\s', out, re.MULTILINE))


def fork_conversation(conversation):
    """Create a forked copy before opening windows so neither pane shows /fork or a conflict warning."""
    before = conversation_ids()
    child, terminal = pty.fork()
    if child == 0:
        os.execvpe('agy', ['agy', '--resume', conversation], {**ENV, 'TERM': 'xterm-256color', 'COLORTERM': 'truecolor'})
    try:
        fcntl.ioctl(terminal, termios.TIOCSWINSZ, bytes([40, 0, 100, 0, 0, 0, 0, 0]))
        buf = ''
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            if select.select([terminal], [], [], 0.2)[0]:
                try:
                    data = os.read(terminal, 65536)
                except OSError:
                    break
                if not data:
                    break
                buf += data.decode('utf-8', 'replace')
                if 'for shortcuts' in buf:
                    break
        os.write(terminal, b'/fork\r')
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if select.select([terminal], [], [], 0.2)[0]:
                try:
                    os.read(terminal, 65536)
                except OSError:
                    break
            created = conversation_ids() - before
            if created:
                return sorted(created)[0]
        sys.exit('Could not find the forked agy conversation.')
    finally:
        try:
            os.kill(child, signal.SIGTERM)
            for _ in range(10):
                if os.waitpid(child, os.WNOHANG)[0] == child:
                    break
                time.sleep(0.1)
            else:
                os.kill(child, signal.SIGKILL)
                os.waitpid(child, 0)
        except OSError:
            pass
        os.close(terminal)


def formulas(prompt):
    prompt.enter('clear', 0.5)
    prompt.enter(r'$$i\hbar\,\partial_t \psi = \left( -\frac{\hbar^2}{2m} \nabla^2 + V \right) \psi$$')
    prompt.enter(r'$G_{\mu\nu} + \Lambda g_{\mu\nu} = 8\pi G\, T_{\mu\nu} / c^4$')


def one_terminal(kind, x, y, width, height, conversation):
    w, upper = (width - 3 * GAP) // 2, (height - 3 * GAP) // 2 + 120
    right = x + 2 * GAP + w
    # Ghostty cannot be scrolled from here, so it gets only the part of the note that fits.
    show = f'{PURRTEX} demo/logistic.md' if kind is Window else f"sed '/^which is the same/,$d' demo/logistic.md | {PURRTEX}"
    note = kind(right, y + GAP, w, upper, *output(show), title='purrtex demo/logistic.md')
    prompt = kind(right, y + 2 * GAP + upper, w, height - 3 * GAP - upper)
    session = agy(kind, x + GAP, y + GAP, w, height - 2 * GAP, conversation)
    time.sleep(2)
    formulas(prompt)
    note.control('scroll-window', 'start')
    return [session]


def compare_picture(x, y, width, height, conversation, second):
    w, h = (width - 3 * GAP) // 2, height - 2 * GAP
    sessions = [agy(Ghostty, x + 2 * GAP + w, y + GAP, w, h, second, 'Ghostty: '),
                agy(Window, x + GAP, y + GAP, w, h, conversation, 'Kitty: ')]
    time.sleep(5)
    return sessions


def combined_picture(x, y, width, height, conversation, second):
    w, upper = (width - 3 * GAP) // 2, (height - 3 * GAP) // 2 + 90
    left, right, lower = x + GAP, x + 2 * GAP + w, height - 3 * GAP - upper
    ghostty = agy(Ghostty, right, y + GAP, w, upper, second, 'Ghostty: ')
    note = Window(left, y + 2 * GAP + upper, w, lower, *output(f'{PURRTEX} demo/logistic.md'), title='Kitty: purrtex demo/logistic.md')
    prompt = Window(right, y + 2 * GAP + upper, w, lower, title='Kitty: zsh')
    kitty = agy(Window, left, y + GAP, w, upper, conversation, 'Kitty: ')
    time.sleep(2)
    formulas(prompt)
    note.control('scroll-window', 'start')
    return [ghostty, kitty]


def capture(desktop, number, area, path):
    """Take the picture when only the windows of this script and the wallpaper are in front."""
    ours = {window.process_number() for window in windows}
    for _ in range(8):
        for window in windows:  # the last one keeps the focus
            window.control('focus-window')
            time.sleep(0.2)
        time.sleep(0.4)
        print(file=desktop.stdin, flush=True)
        order = desktop.stdout.readline().split()
        if set(order[:len(ours)]) == ours and order[len(ours)] == number:
            subprocess.run(['screencapture', '-x', '-R', ','.join(map(str, area)), path], check=True)
            return
    sys.exit('Another window is in front. No picture was taken.')


if __name__ == '__main__':
    which, *conversations = sys.argv[1:] or ['help']
    if which == 'type':
        sys.exit(type_into(*conversations))
    if which in ('kitty', 'ghostty') and len(conversations) == 1:
        conversation, second = str(UUID(conversations[0])), None
    elif which in ('compare', 'combined') and len(conversations) in (1, 2):
        conversation = str(UUID(conversations[0]))
        second = str(UUID(conversations[1])) if len(conversations) == 2 else None
    else:
        sys.exit(__doc__)
    subprocess.run(['cargo', 'build', '--release', '--locked'], cwd=PURRTEX_REPO, check=True)
    if which in ('compare', 'combined') and second is None:
        second = fork_conversation(conversation)
    desktop = subprocess.Popen(['swift', f'{UTILS}/desktop.swift', WALLPAPER], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    with tempfile.TemporaryDirectory() as sockets:
        try:
            number, *area = desktop.stdout.readline().split() or sys.exit('The screen is locked.')
            area = [int(value) for value in area]
            if which in ('kitty', 'ghostty'):
                sessions = one_terminal(Window if which == 'kitty' else Ghostty, *area, conversation)
            else:
                sessions = (compare_picture if which == 'compare' else combined_picture)(*area, conversation, second)
            for session in sessions:
                if isinstance(session, Ghostty):
                    continue  # Ghostty has no remote get-text command.
                wait_ready(session)
                dismiss_banners(session)
            time.sleep(2)
            os.makedirs(PICTURES, exist_ok=True)
            path = f'{PICTURES}/agy-{which}.png'
            capture(desktop, number, area, path)
            print(path)
        finally:
            for window in windows:
                window.close()
            desktop.stdin.close()
            desktop.wait()
