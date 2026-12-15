#!/usr/bin/env python3
"""Record a terminal session from a tape file as a video and screenshots.

    record.py TAPE...

A tape runs commands in a real pseudo-terminal, types into it and presses
keys, and saves what the screen shows: PNG screenshots and MP4 or GIF
videos. The screen is emulated with pyte and drawn with Pillow, so no
display is needed. The tape commands are listed in docs/media/README.md.
"""
import argparse
import fcntl
import os
import pty
import re
import select
import shlex
import signal
import struct
import subprocess
import sys
import termios
import time

import pyte
from fontTools.ttLib import TTFont
from PIL import Image, ImageDraw, ImageFont

FONT_DIRS = ["/usr/share/fonts/truetype", "/usr/share/fonts", "/Library/Fonts",
             os.path.expanduser("~/.local/share/fonts"), os.path.expanduser("~/Library/Fonts")]
FONTS = {  # regular, bold; the first one found is used, then the next as fallback
    "Fira Code": ("FiraCode-Regular.ttf", "FiraCode-Bold.ttf"),
    "DejaVu Sans Mono": ("DejaVuSansMono.ttf", "DejaVuSansMono-Bold.ttf"),
}

# Tokyo Night terminal colors, for programs that use the 16 basic colors.
ANSI = {
    "black": "15161e", "red": "f7768e", "green": "9ece6a", "brown": "e0af68",
    "blue": "7aa2f7", "magenta": "bb9af7", "cyan": "7dcfff", "white": "a9b1d6",
    "brightblack": "414868", "brightred": "f7768e", "brightgreen": "9ece6a",
    "brightbrown": "e0af68", "brightyellow": "e0af68", "yellow": "e0af68",
    "brightblue": "7aa2f7", "brightmagenta": "bb9af7", "brightcyan": "7dcfff",
    "brightwhite": "c0caf5",
}
DEFAULT_FG, DEFAULT_BG = "c0caf5", "1a1b26"
CHROME = "16161e"  # window title bar and border
BACKDROP = "0f0f14"  # around the window in videos

KEYS = {
    "enter": "\r", "tab": "\t", "esc": "\x1b", "space": " ", "backspace": "\x7f",
    "up": "\x1b[A", "down": "\x1b[B", "right": "\x1b[C", "left": "\x1b[D",
    "home": "\x1b[H", "end": "\x1b[F", "pgup": "\x1b[5~", "pgdown": "\x1b[6~",
}


class Screen(pyte.Screen):
    """A pyte screen that also knows REP (repeat the last character), which
    TUI renderers use to draw long lines."""

    last = " "

    def draw(self, data):
        if data:
            self.last = data[-1]
        super().draw(data)

    def repeat_last(self, count=1, *args, **kwargs):
        self.draw(self.last * max(count, 1))


class Stream(pyte.ByteStream):
    csi = dict(pyte.ByteStream.csi, b="repeat_last")


def find_font(name):
    for d in FONT_DIRS:
        for root, _, files in os.walk(d):
            if name in files:
                return os.path.join(root, name)
    return None


def rgb(hexstr):
    return tuple(int(hexstr[i:i + 2], 16) for i in (0, 2, 4))


class Painter:
    """Draws a pyte screen in a terminal window."""

    def __init__(self, cols, rows, title, scale, size=15):
        self.cols, self.rows, self.title, self.s = cols, rows, title, scale
        self.fonts = []  # [(regular, bold, cmap)]
        for regular, bold in FONTS.values():
            r, b = find_font(regular), find_font(bold)
            if r:
                cmap = TTFont(r).getBestCmap()
                self.fonts.append((ImageFont.truetype(r, size * scale),
                                   ImageFont.truetype(b or r, size * scale), cmap))
        if not self.fonts:
            sys.exit("no monospace font found: install Fira Code or DejaVu Sans Mono")
        f = self.fonts[0][0]
        self.cw = round(f.getlength("M"))
        asc, desc = f.getmetrics()
        self.ch = round((asc + desc) * 1.12)
        self.base = (self.ch - asc - desc) // 2
        self.pad = 14 * scale
        self.bar = 34 * scale
        self.w = cols * self.cw + 2 * self.pad
        self.h = rows * self.ch + 2 * self.pad + self.bar
        self.glyph_font = {}

    def font_for(self, ch, bold):
        i = self.glyph_font.get(ch)
        if i is None:
            i = next((n for n, f in enumerate(self.fonts) if ord(ch) in f[2]), 0)
            self.glyph_font[ch] = i
        return self.fonts[i][1 if bold else 0]

    def window(self, screen, cursor=True):
        s = self.s
        img = Image.new("RGBA", (self.w, self.h), (0, 0, 0, 0))
        d = ImageDraw.Draw(img)
        d.rounded_rectangle((0, 0, self.w - 1, self.h - 1), radius=10 * s, fill=rgb(CHROME))
        for i, c in enumerate(("ff5f57", "febc2e", "28c840")):
            x, y = 20 * s + i * 20 * s, self.bar // 2
            d.ellipse((x - 6 * s, y - 6 * s, x + 6 * s, y + 6 * s), fill=rgb(c))
        tf = self.fonts[0][0]
        tw = tf.getlength(self.title)
        d.text(((self.w - tw) / 2, (self.bar - self.ch) / 2 + self.base), self.title,
               font=tf, fill=rgb("787c99"), features=["-liga", "-calt"])
        ox, oy = self.pad, self.bar + self.pad - 4 * s
        d.rectangle((s, self.bar, self.w - 1 - s, self.h - 1 - 10 * s), fill=rgb(DEFAULT_BG))
        d.rounded_rectangle((s, self.bar + 10 * s, self.w - 1 - s, self.h - 1 - s),
                            radius=10 * s, fill=rgb(DEFAULT_BG))
        self.grid(d, screen, ox, oy, cursor)
        return img

    def grid(self, d, screen, ox, oy, cursor):
        cw, ch = self.cw, self.ch
        # Backgrounds first, so text and lines draw over them.
        for y in range(self.rows):
            line = screen.buffer[y]
            for x in range(self.cols):
                c = line[x]
                fg, bg = color(c.fg, DEFAULT_FG), color(c.bg, DEFAULT_BG)
                if c.reverse:
                    fg, bg = bg, fg
                if bg != DEFAULT_BG:
                    d.rectangle((ox + x * cw, oy + y * ch, ox + (x + 1) * cw - 1, oy + (y + 1) * ch - 1), fill=rgb(bg))
        for y in range(self.rows):
            line = screen.buffer[y]
            for x in range(self.cols):
                c = line[x]
                if not c.data or c.data == " ":
                    continue
                fg, bg = color(c.fg, DEFAULT_FG), color(c.bg, DEFAULT_BG)
                if c.reverse:
                    fg, bg = bg, fg
                px, py = ox + x * cw, oy + y * ch
                if not self.shape(d, c.data, px, py, rgb(fg)):
                    f = self.font_for(c.data[0], c.bold)
                    d.text((px, py + self.base), c.data, font=f, fill=rgb(fg), features=["-liga", "-calt"])
        if cursor and not screen.cursor.hidden:
            x, y = screen.cursor.x, screen.cursor.y
            if x < self.cols and y < self.rows:
                d.rectangle((ox + x * cw, oy + y * ch, ox + (x + 1) * cw - 1, oy + (y + 1) * ch - 1),
                            fill=rgb("c0caf5"))

    def shape(self, d, chr_, x, y, fg):
        """Draws box-drawing and block characters edge to edge, so lines
        and bars join up. Returns False for any other character."""
        cw, ch, s = self.cw, self.ch, self.s
        mx, my = x + cw // 2, y + ch // 2
        lw = max(1, s)
        if chr_ == "─":
            d.rectangle((x, my, x + cw - 1, my + lw - 1), fill=fg)
        elif chr_ == "│":
            d.rectangle((mx, y, mx + lw - 1, y + ch - 1), fill=fg)
        elif chr_ in "╭╮╰╯":
            r = max(min(cw, ch) // 2 - 1, 1)
            right = chr_ in "╭╰"  # the line leaves to the right
            down = chr_ in "╭╮"  # and down
            # straight parts from the arc to the cell edges
            hx0, hx1 = (mx + r, x + cw - 1) if right else (x, mx - r)
            vy0, vy1 = (my + r, y + ch - 1) if down else (y, my - r)
            if hx1 >= hx0:
                d.rectangle((hx0, my, hx1, my + lw - 1), fill=fg)
            if vy1 >= vy0:
                d.rectangle((mx, vy0, mx + lw - 1, vy1), fill=fg)
            cx = mx + r if right else mx - r
            cy = my + r if down else my - r
            box = (cx - r, cy - r, cx + r + lw - 1, cy + r + lw - 1)
            start = {"╭": 180, "╮": 270, "╰": 90, "╯": 0}[chr_]
            d.arc(box, start, start + 90, fill=fg, width=lw)
        elif "▁" <= chr_ <= "█":
            n = ord(chr_) - ord("▁") + 1
            h = round(ch * n / 8)
            d.rectangle((x, y + ch - h, x + cw - 1, y + ch - 1), fill=fg)
        elif chr_ == "▌":
            d.rectangle((x, y, x + cw // 2 - 1, y + ch - 1), fill=fg)
        else:
            return False
        return True


# pyte turns 256-color indexes 0-15 into xterm's colors; use the palette.
XTERM16 = dict(zip(
    ["000000", "cd0000", "00cd00", "cdcd00", "0000ee", "cd00cd", "00cdcd", "e5e5e5",
     "7f7f7f", "ff0000", "00ff00", "ffff00", "5c5cff", "ff00ff", "00ffff", "ffffff"],
    ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
     "brightblack", "brightred", "brightgreen", "brightyellow", "brightblue",
     "brightmagenta", "brightcyan", "brightwhite"]))


def color(c, default):
    if c == "default":
        return default
    if c.lower() in XTERM16:
        return ANSI.get(XTERM16[c.lower()], default)
    if len(c) == 6 and all(ch in "0123456789abcdefABCDEF" for ch in c):
        return c.lower()
    return ANSI.get(c, default)


class Session:
    def __init__(self, tape):
        self.tape = tape
        self.dir = os.path.dirname(os.path.abspath(tape))
        self.repo = os.getcwd()  # paths in tapes are relative to where record.py runs
        self.cleanups = []
        self.cols, self.rows, self.fps, self.scale = 110, 30, 15, 2
        self.typing, self.title = 0.045, "crunch-rs"
        self.env = dict(os.environ, TERM="xterm-256color", COLORTERM="truecolor")
        self.env.setdefault("CRUNCH_DEMO", os.path.join(os.environ.get("TMPDIR", "/tmp"), "crunch-demo"))
        self.cwd = self.repo
        self.outputs, self.gifs, self.pid, self.fd = [], [], None, None
        self.recording, self.ffmpeg, self.clock = True, None, 0.0
        self.frame, self.frames = None, 0
        self.painter = None
        self.poster = None  # seconds into the video of the first snapshot

    # The pty and the frame clock.

    def spawn(self, cmd):
        self.screen = Screen(self.cols, self.rows)
        self.stream = Stream(self.screen)
        self.painter = Painter(self.cols, self.rows, self.title, self.scale)
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(self.cwd)
            env = dict(self.env)
            if "PS1" in env:
                # bash -c drops PS1 from its environment, since it isn't
                # interactive, so carry it under another name.
                env["TAPE_PS1"] = env.pop("PS1")
                cmd = 'export PS1="$TAPE_PS1"; unset TAPE_PS1; ' + cmd
            os.execvpe("bash", ["bash", "-c", cmd], env)
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", self.rows, self.cols, 0, 0))
        self.pid, self.fd = pid, fd
        self.start_video()

    def read(self, timeout):
        r, _, _ = select.select([self.fd], [], [], timeout)
        if r:
            try:
                data = os.read(self.fd, 65536)
            except OSError:
                return
            self.stream.feed(data)
            # Answer the terminal queries a TUI makes at start.
            if b"\x1b[6n" in data:
                os.write(self.fd, f"\x1b[{self.screen.cursor.y + 1};{self.screen.cursor.x + 1}R".encode())
            if b"\x1b]11;?" in data:
                os.write(self.fd, b"\x1b]11;rgb:1a1a/1b1b/2626\x1b\\")

    def advance(self, seconds):
        """Runs the terminal for seconds, writing a video frame on each tick."""
        end = time.monotonic() + seconds
        tick = 1.0 / self.fps
        while True:
            now = time.monotonic()
            if now >= end:
                break
            next_tick = self.clock + tick
            self.read(max(0.0, min(end, next_tick) - now))
            if time.monotonic() >= next_tick:
                self.clock = next_tick
                self.emit()

    def emit(self):
        if not (self.recording and self.ffmpeg):
            return
        if self.screen.dirty or self.frame is None:
            img = Image.new("RGB", (self.vw, self.vh), rgb(BACKDROP))
            win = self.painter.window(self.screen)
            img.paste(win, ((self.vw - win.width) // 2, (self.vh - win.height) // 2), win)
            self.frame = img.tobytes()
            self.screen.dirty.clear()
        self.ffmpeg.stdin.write(self.frame)
        self.frames += 1

    def start_video(self):
        if not self.outputs:
            return
        p = self.painter
        margin = 24 * self.scale
        self.vw, self.vh = (p.w + 2 * margin + 1) // 2 * 2, (p.h + 2 * margin + 1) // 2 * 2
        self.mp4 = next((o for o in self.outputs if o.endswith(".mp4")), self.outputs[0] + ".tmp.mp4")
        os.makedirs(os.path.dirname(self.mp4), exist_ok=True)
        self.ffmpeg = subprocess.Popen(
            ["ffmpeg", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24",
             "-s", f"{self.vw}x{self.vh}", "-r", str(self.fps), "-i", "-",
             "-c:v", "libx264", "-preset", "slow", "-tune", "animation", "-crf", "26",
             "-pix_fmt", "yuv420p", "-movflags", "+faststart", self.mp4],
            stdin=subprocess.PIPE)
        self.clock = time.monotonic()

    def finish(self):
        for c in self.cleanups:
            subprocess.run(["bash", "-c", c], cwd=self.repo, env=self.env, stdout=subprocess.DEVNULL)
        if self.pid:
            # An interactive shell ignores SIGTERM; SIGHUP ends it and its jobs.
            for sig in (signal.SIGHUP, signal.SIGKILL):
                try:
                    os.kill(self.pid, sig)
                except ProcessLookupError:
                    break
                for _ in range(30):
                    if os.waitpid(self.pid, os.WNOHANG)[0]:
                        break
                    time.sleep(0.1)
                else:
                    continue
                break
        if not self.ffmpeg:
            return
        self.ffmpeg.stdin.close()
        if self.ffmpeg.wait() != 0:
            sys.exit(f"{self.tape}: ffmpeg failed")
        for out in self.outputs:
            if out.endswith(".gif"):
                self.gif(out, 0, None)
        for out, start, end in self.gifs:
            self.gif(out, start, end)
        if self.mp4 in self.outputs:
            # A poster frame for <video>: the first snapshot, or a third of the way in.
            secs = self.frames / self.fps
            at = min(self.poster, secs - 0.5) if self.poster is not None else secs / 3
            subprocess.run(
                ["ffmpeg", "-loglevel", "error", "-y", "-ss", f"{at:.1f}",
                 "-i", self.mp4, "-frames:v", "1", "-q:v", "3", os.path.splitext(self.mp4)[0] + ".jpg"],
                check=True)
        else:
            os.remove(self.mp4)
        print(f"{self.tape}: {self.frames / self.fps:.0f}s, {', '.join(self.outputs)}")

    def gif(self, out, start, end):
        """Makes a GIF of the video from start to end seconds. Half size,
        10 fps and one shared palette keep it small."""
        span = ["-ss", str(start)] + (["-to", str(end)] if end else [])
        os.makedirs(os.path.dirname(out), exist_ok=True)
        subprocess.run(
            ["ffmpeg", "-loglevel", "error", "-y"] + span + ["-i", self.mp4, "-vf",
             "fps=10,scale=iw/2:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=128:stats_mode=diff[p];"
             "[b][p]paletteuse=dither=none:diff_mode=rectangle", out], check=True)

    def send(self, text):
        os.write(self.fd, text.encode())

    # Tape commands.

    def run(self):
        with open(self.tape) as f:
            lines = f.read().splitlines()
        try:
            for n, line in enumerate(lines, 1):
                line = line.strip()
                if not line or line.startswith("#"):
                    continue
                try:
                    self.do(line)
                except Exception as e:
                    sys.exit(f"{self.tape}:{n}: {line}: {e}")
        finally:
            self.finish()

    def expand(self, s):
        """Expands $VAR and ${VAR} from the tape's environment."""
        return re.sub(r"\$(\w+)|\$\{(\w+)\}", lambda m: self.env.get(m.group(1) or m.group(2), ""), s)

    def path(self, p):
        return os.path.join(self.repo, p)

    def do(self, line):
        cmd, _, rest = line.partition(" ")
        args = shlex.split(rest)
        if cmd == "set":
            k, v = args
            if k in ("cols", "rows", "fps", "scale"):
                setattr(self, k, int(v))
            elif k == "typing":
                self.typing = float(v)
            elif k == "title":
                self.title = v
            else:
                raise ValueError(f"unknown setting {k}")
        elif cmd == "env":
            k, _, v = rest.partition("=")
            self.env[k.strip()] = self.expand(v.strip())
        elif cmd == "cd":
            self.cwd = self.expand(rest.strip())
        elif cmd == "output":
            self.outputs.append(self.path(rest.strip()))
        elif cmd == "gif":
            # gif PATH START END: a clip of the video, in seconds.
            self.gifs.append((self.path(args[0]), float(args[1]), float(args[2])))
        elif cmd == "sh":
            # Runs outside the recorded terminal, for setup.
            subprocess.run(["bash", "-c", rest], cwd=self.repo, env=self.env, check=True,
                           stdout=subprocess.DEVNULL)
        elif cmd == "cleanup":
            # Runs at the end, even when the tape fails.
            self.cleanups.append(rest)
        elif cmd == "spawn":
            self.spawn(rest)
        elif cmd == "hide":
            self.recording = False
        elif cmd == "show":
            self.recording = True
            self.screen.dirty.update(range(self.rows))
        elif cmd == "type":
            text = rest.strip()
            if len(text) >= 2 and text[0] == text[-1] and text[0] in "\"'":
                text = text[1:-1]
            for c in text:
                self.send(c)
                self.advance(self.typing if self.recording else 0.002)
        elif cmd == "key":
            name, count = args[0], int(args[1]) if len(args) > 1 else 1
            for _ in range(count):
                if name.startswith("ctrl+"):
                    self.send(chr(ord(name[5:].lower()) - 96))
                else:
                    self.send(KEYS.get(name, name))
                self.advance(0.25 if self.recording else 0.05)
        elif cmd == "enter":
            self.send("\r")
            self.advance(0.1)
        elif cmd == "sleep":
            self.advance(float(args[0]))
        elif cmd == "wait":
            pattern, timeout = re.compile(args[0]), float(args[1]) if len(args) > 1 else 15
            end = time.monotonic() + timeout
            while not pattern.search("\n".join(self.screen.display)):
                if time.monotonic() > end:
                    raise TimeoutError(f"{args[0]!r} not on screen:\n" + "\n".join(self.screen.display))
                self.advance(0.1)
        elif cmd == "snapshot":
            out = self.path(args[0])
            os.makedirs(os.path.dirname(out), exist_ok=True)
            painter = self.painter
            if "trim" in args[1:]:
                # snapshot PATH trim: end the window after the last line of text.
                used = [y for y, line in enumerate(self.screen.display) if line.strip()]
                rows = (used[-1] + 2) if used else 1
                painter = Painter(self.cols, min(rows, self.rows), self.title, self.scale)
            painter.window(self.screen, cursor=False).save(out, optimize=True)
            if self.recording and self.poster is None:
                self.poster = self.frames / self.fps
        else:
            raise ValueError(f"unknown command {cmd}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("tapes", nargs="+")
    a = ap.parse_args()
    for t in a.tapes:
        Session(t).run()


if __name__ == "__main__":
    main()
