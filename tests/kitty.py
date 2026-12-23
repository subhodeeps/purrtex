"""Feed the output of purrtex to the screen engine of Kitty, without a window, and compare what it shows.

Called by tests/kitty.rs as: kitty +launch tests/kitty.py FILE
"""
import json
import sys

from kitty.fast_data_types import Screen, set_options
from kitty.options.types import Options


class Callbacks:
    """Kitty calls these for titles, colors and answers, none of which is tested here."""

    def __getattr__(self, name):
        return lambda *args, **kw: None


def feed(screen, data):
    data = memoryview(data)
    while data:
        n = screen.test_commit_write_buffer(data, screen.test_create_write_buffer())
        data = data[n:]
        screen.test_parse_written_data()


def rows(screen):
    """The text in view, one character for each cell. Anchors are blank, and the second cell of a wide character is left out."""
    out = []
    for y in range(screen.lines):
        line = screen.visual_line(y)
        cells = []
        x = 0
        while x < screen.columns:
            char = (line[x] or ' ')[0]
            cells.append(' ' if char in '\0\U0010eeee' else char)
            x += max(1, line.width(x))
        out.append(''.join(cells).rstrip())
    return out


def pictures(screen, cell):
    """Row, column, columns and rows of each picture in view."""
    screen.update_only_line_graphics_data()
    dx, dy = 2 / screen.columns, 2 / screen.lines
    layers = screen.grman.update_layers(screen.scrolled_by, -1, 1, dx, dy, screen.columns, screen.lines, *cell)
    out = []
    for layer in layers:
        r = layer['dest_rect']
        row, col = round((1 - r['top']) / dy), round((r['left'] + 1) / dx)
        size = round((r['right'] - r['left']) / dx), round((r['top'] - r['bottom']) / dy)
        pixel = layer['src_rect'] == {'left': 0.0, 'top': 0.0, 'right': 1.0, 'bottom': 1.0} and size == (1, 1)
        if not pixel:
            out.append([row, col, *size])
    return sorted(out)


def main():
    set_options(Options())
    with open(sys.argv[1]) as f:
        data = json.load(f)
    cell, count = data['cell'], 0
    for n, session in enumerate(data['sessions']):
        lines, columns = session['size']
        screen = Screen(Callbacks(), lines, columns, 5000, *cell, 0, Callbacks())
        for k, (output, views) in enumerate(zip(session['output'], session['steps'])):
            feed(screen, output.encode())
            for view in views:
                screen.scroll(99999, False)
                if view['back']:
                    screen.scroll(view['back'], True)
                where = f'session {n}, step {k}, {view["back"]} rows back'
                assert rows(screen) == view['rows'], f'{where}: text\n{rows(screen)}\n{view["rows"]}'
                # Kitty reports only what is in view
                wanted = [p for p in view['pictures'] if p[0] < lines and p[0] + p[3] > 0]
                shown = pictures(screen, cell)
                assert shown == wanted, f'{where}: pictures\n{shown}\n{wanted}'
                count += 1
            screen.scroll(99999, False)
    print(count, 'views agree')


main()
