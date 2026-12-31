#!/usr/bin/python3
"""Stands in for every program that linux.sh starts or asks, under the name it is called by.

The folder of the link it is called through holds its instructions and records what it did.
"""

import json
import os
import shlex
import signal
import socket
import subprocess
import sys

here, name = os.path.split(sys.argv[0])
arguments = sys.argv[1:]


def path(file):
    return os.path.join(here, "..", "state", file)


def after(option):
    return arguments[arguments.index(option) + 1]


def record(file, text):
    with open(path(file), "a") as output:
        output.write(text + "\n")


def reading(what, answers):
    """One answer after the other; the last one stays."""
    record(what + ".readings", "")
    with open(path(what + ".readings")) as readings:
        return answers[min(len(readings.readlines()), len(answers)) - 1]


def listen_on(address, family=socket.AF_INET):
    listener = socket.socket(family)
    listener.bind(address)
    listener.listen()
    return listener


if os.path.exists(path(name + ".fails")):
    sys.exit("told to fail")

match name:
    case "Xvfb" | "dbus-daemon":
        os.write(5, b"ready\n")
    case "openbox":
        subprocess.run(shlex.split(after("--startup")), check=True)
    case "pipewire":
        os.chdir(os.environ["XDG_RUNTIME_DIR"])
        listener = listen_on("pipewire-0", socket.AF_UNIX)
    case "x11vnc":
        if os.path.exists(path("x11vnc.hangs")):
            record("x11vnc.hung", "")
            signal.pause()
        listener = listen_on(("0.0.0.0" if os.path.exists(path("x11vnc.open")) else "127.0.0.1", 0))
        with open(after("-flag"), "w") as flag:
            flag.write(f"PORT={listener.getsockname()[1]}\n")
    case "gdbus":
        print("(<false>,)" if "Locked" in arguments else "(true,)")
        sys.exit()
    case "import":
        print("picture")
        sys.exit()
    case "magick":
        print(sys.stdin.read() + json.dumps(arguments))
        sys.exit()
    case "curl":
        with open(after("--config")) as config:
            record("curl.address", config.read())
        record("curl.arguments", " ".join(arguments))
        record("curl.body", sys.stdin.read())
        print(204, end="")
        sys.exit()
    case "xdotool":
        with open(path("windows")) as file:
            screen = json.load(file)
        match arguments:
            case ["search", *_]:
                print("\n".join(screen["windows"]))
            case ["getactivewindow"]:
                print(reading("active", screen.get("actives") or [screen["active"]]))
            case ["getwindowpid", window]:
                print(screen["windows"][window]["process"])
            case ["getwindowname", _]:
                title = reading("title", screen.get("titles") or [screen.get("title")])
                if os.path.exists(path("delivered")):
                    title = screen.get("titleAfterDelivery", title)
                if title is None:
                    sys.exit("no such window")
                print(title)
            case ["getwindowgeometry", "--shell", window]:
                x, y, width, height = screen["windows"][window]["area"]
                print(f"X={x}\nY={y}\nWIDTH={width}\nHEIGHT={height}")
            case ["mousemove", x, y, "getmouselocation", "--shell"]:
                print(f"X={x}\nY={y}\nWINDOW={screen['under']}")
            case ["type", *_]:
                record("delivered", "type " + sys.stdin.read())
            case _:
                record("delivered", " ".join(arguments))
        sys.exit()
    case "pactl" | "xauth":
        sys.exit()

signal.pause()
