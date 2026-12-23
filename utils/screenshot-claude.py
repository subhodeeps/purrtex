#!/usr/bin/env python3
"""Capture the dotfiles desktop and the Claude Code screenshots for purrtex.

    utils/screenshot-claude.py desktop FILE              fastfetch, a plot, a program and mactop, about 35 seconds
    utils/screenshot-claude.py combined CONVERSATION     three Kitty windows and one of Ghostty, about 15 seconds
    utils/screenshot-claude.py kitty CONVERSATION        Kitty only
    utils/screenshot-claude.py ghostty CONVERSATION      Ghostty only
    utils/screenshot-claude.py compare CONVERSATION      Kitty on the left, Ghostty on the right

The last four go to screenshots/claude-*.png in purrtex, and the combined one also to screenshot/latex.png.
FILE is a JSON file with the content of the desktop picture: "picture" (where it goes), "folder", "image" (the plot),
"listing" (a command, whose output stands above the plot), "commands" (each with the seconds to wait after it) and
"height" of the window they run in.
CONVERSATION is the ID of a Claude Code conversation in this folder. All open apps are hidden during this time
and come back at the end. Leave the keyboard and the mouse alone: if another window comes to the front, no
picture is taken. The app that runs the script needs the permission for screen recording.
"""
import fcntl
import glob
import json
import os
import pty
import re
import select
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import termios
import time
import tty
import uuid

HOME = os.environ['HOME']
REPO = os.environ.get('DOTFILES_MACOS', f'{HOME}/dotfiles_macos')
UTILS = os.path.join(REPO, 'utils')
PURRTEX_REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WALLPAPER = f'{REPO}/wallpaper/mandelbrot_set_7680x4320.png'
KITTY = '/Applications/kitty.app/Contents/MacOS/kitty'
PURRTEX = f'{HOME}/.local/bin/purrtex'
PICTURES = f'{PURRTEX_REPO}/screenshots'
GAP = 10  # points between the windows
CELL = 6.5, 14.5  # points, for the font size 11 in Ghostty, which takes its window size in cells

# The windows get these variables only, and none of the program that runs the script.
ENV = {name: os.environ[name] for name in ('HOME', 'USER', 'TMPDIR')}
ENV.update(LOGNAME=ENV['USER'], SHELL='/bin/zsh', LANG='en_US.UTF-8',
           PATH=f'{HOME}/.local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin')

windows = []
copies = []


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
        subprocess.run([KITTY, '@', '--to', f'unix:{socket}', *command], input=text, text=True, capture_output=True)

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


def desktop_picture(x, y, width, height, content):
    """Fastfetch and a listing, a plot, a program, and mactop with its load."""
    folder, image = os.path.expanduser(content['folder']), os.path.expanduser(content['image'])
    w, h, upper = (width - 3 * GAP) // 2, content['height'], 480
    left, right = x + GAP, x + 2 * GAP + w
    Window(right, y + 2 * GAP + h, w, height - 3 * GAP - h, '/opt/homebrew/bin/mactop', title='mactop')
    program = Window(right, y + GAP, w, h, folder=folder)
    name = f'{os.path.basename(os.path.dirname(image))}/{os.path.basename(image)}'
    # The first command removes fastfetch, so the listing stands above the plot.
    rows = len(subprocess.run(content['listing'], shell=True, cwd=folder, env=ENV, capture_output=True).stdout.splitlines()) + 1
    plot = output(f'{content["listing"]}; {os.path.dirname(KITTY)}/kitten icat --place 100x{27 - rows}@2x{rows} --scale-up {shlex.quote(image)}')
    Window(left, y + 2 * GAP + upper, w, height - 3 * GAP - upper, *plot, title=f'{content["listing"]}; kitten icat {name}', folder=folder)
    Window(left, y + GAP, w, upper, title='zsh', folder=folder)
    time.sleep(2)
    program.enter('clear', 0.4)
    for line, wait in content['commands']:
        program.enter(line, wait)
    time.sleep(18)  # until mactop shows the load


def second(conversation):
    """Copy the conversation, because Claude Code prints a notice when one is open twice. The copy is deleted at the end."""
    folder = f'{HOME}/.claude/projects/{re.sub("[^A-Za-z0-9]", "-", REPO)}'
    copy = str(uuid.uuid4())
    with open(f'{folder}/{conversation}.jsonl') as source, open(f'{folder}/{copy}.jsonl', 'x') as target:
        target.write(source.read().replace(conversation, copy))
    copies.append(f'{folder}/{copy}.jsonl')
    return copy


def claude(kind, x, y, width, height, conversation, name=''):
    return kind(x, y, width, height, PURRTEX, 'claude', '--resume', conversation, title=name + 'purrtex claude')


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
    session = claude(kind, x + GAP, y + GAP, w, height - 2 * GAP, conversation)
    time.sleep(2)
    formulas(prompt)
    note.control('scroll-window', 'start')
    return [session]


def compare_picture(x, y, width, height, conversation):
    w, h = (width - 3 * GAP) // 2, height - 2 * GAP
    sessions = [claude(Ghostty, x + 2 * GAP + w, y + GAP, w, h, second(conversation), 'Ghostty: '),
                claude(Window, x + GAP, y + GAP, w, h, conversation, 'Kitty: ')]
    time.sleep(5)
    return sessions


def combined_picture(x, y, width, height, conversation):
    w, upper = (width - 3 * GAP) // 2, (height - 3 * GAP) // 2 + 90
    left, right, lower = x + GAP, x + 2 * GAP + w, height - 3 * GAP - upper
    ghostty = claude(Ghostty, right, y + GAP, w, upper, second(conversation), 'Ghostty: ')
    note = Window(left, y + 2 * GAP + upper, w, lower, *output(f'{PURRTEX} demo/logistic.md'), title='Kitty: purrtex demo/logistic.md')
    prompt = Window(right, y + 2 * GAP + upper, w, lower, title='Kitty: zsh')
    kitty = claude(Window, left, y + GAP, w, upper, conversation, 'Kitty: ')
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
    which, *conversation = sys.argv[1:] or ['help']
    if which == 'type':
        sys.exit(type_into(*conversation))
    if (which, len(conversation)) not in (('desktop', 1), ('combined', 1), ('kitty', 1), ('ghostty', 1), ('compare', 1)):
        sys.exit(__doc__)
    desktop = subprocess.Popen(['swift', f'{UTILS}/desktop.swift', WALLPAPER], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    with tempfile.TemporaryDirectory() as sockets:
        try:
            number, *area = desktop.stdout.readline().split() or sys.exit('The screen is locked.')
            area = [int(value) for value in area]
            if which == 'desktop':
                with open(conversation[0]) as file:
                    content = json.load(file)
                desktop_picture(*area, content)
                capture(desktop, number, area, os.path.expanduser(content['picture']))
            else:
                if which in ('kitty', 'ghostty'):
                    sessions = one_terminal(Window if which == 'kitty' else Ghostty, *area, *conversation)
                else:
                    sessions = (compare_picture if which == 'compare' else combined_picture)(*area, *conversation)
                os.makedirs(PICTURES, exist_ok=True)
                try:
                    capture(desktop, number, area, f'{PICTURES}/claude-{which}.png')
                    if which == 'combined':
                        shutil.copy(f'{PICTURES}/claude-combined.png', f'{REPO}/screenshot/latex.png')
                finally:  # quit it properly, because Claude Code counts a killed start as a failure
                    for text in '/exit', '\r':
                        for session in sessions:
                            session.type(text)
                        time.sleep(0.4)
                    time.sleep(1)
        finally:
            for window in windows:
                window.close()
            for copy in copies:
                os.remove(copy)
            desktop.stdin.close()
            desktop.wait()
