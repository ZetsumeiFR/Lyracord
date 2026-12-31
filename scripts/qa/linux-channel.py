#!/usr/bin/python3
"""Says how the client names the test channel, from the client's own store.

    linux-channel.py <data folder of the client> link     the address that opens the channel
    linux-channel.py <data folder of the client> title    the window title while the channel is open

The title proves which channel is open only if nothing else can have the same one. So both are refused
when a second channel, server, group chat or person has a name that could give this title. The title is
also refused until the client has opened the channel, and when it opened a conversation whose names are
not known. Nothing about any of them is printed.
"""

import json
import sqlite3
import sys
from pathlib import Path


def texts(value):
    """Every text inside a stored value."""
    match value:
        case str():
            yield value
        case dict():
            for inner in value.values():
                yield from texts(inner)
        case list():
            for inner in value:
                yield from texts(inner)


def plain(text):
    return " ".join(text.split()).casefold()


def answer(folder, channel, wanted):
    stores = list(folder.glob("store/*/cache.sqlite"))
    if len(stores) != 1:
        sys.exit(f"the client has {len(stores)} account stores instead of one")
    store = sqlite3.connect(f"{stores[0].as_uri()}?mode=ro", uri=True)

    def rows(table):
        return {key: json.loads(value) for key, value in store.execute(f"select k, v from {table}")}

    servers = {int(key): value["properties"]["name"] for key, value in rows("guilds").items()}
    channels = {place["id"]: place for place in rows("channels").values()}
    users = rows("users")
    place = channels.get(channel)
    if place is None or not place.get("guild_id") or int(place["guild_id"]) not in servers:
        sys.exit("the client does not know the test channel")
    server_name = servers[int(place["guild_id"])]

    def title(of):
        return f"#{of.get('name')} | {servers.get(int(of['guild_id']))} - Discord"

    # Exactly as the client shows them: a voice channel "Test" is no double of "test".
    if [title(other) for other in channels.values() if other.get("guild_id")].count(title(place)) != 1:
        sys.exit("another channel has the same title as the test channel")
    if list(servers.values()).count(server_name) != 1:
        sys.exit("another server has the same name as the one of the test channel")

    # How the client builds the title of a private conversation is not known. So these are not compared as
    # titles: any name that contains the names of the test channel and its server counts, in any case.
    private = [other for other in channels.values() if not other.get("guild_id")]
    imitation = plain(f"{place['name']} | {server_name}")
    for value in [private, users, rows("relationships")]:
        if any(imitation in plain(text) for text in texts(value)):
            sys.exit("a private conversation could have the same title as the test channel")

    if wanted == "link":
        return f"discord://-/channels/{place['guild_id']}/{channel}"

    # The client keeps the ids of the channels it opened, as JSON inside a JSON text.
    opened = rows("prefs").get("quick_switcher.channel_history", "[]")
    opened = json.loads(opened) if isinstance(opened, str) else opened
    if not isinstance(opened, list):
        sys.exit("the client's store has an unexpected form")
    if channel not in opened:
        sys.exit("the client has not opened the test channel")
    people = {person["id"] for person in users.values()}
    for other in opened:
        if other not in channels:
            sys.exit("the client opened a conversation that its store does not name")
        if not channels[other].get("guild_id") and not people.issuperset(channels[other]["recipients"]):
            sys.exit("the client opened a private conversation with a person that its store does not name")
    return title(place)


try:
    print(answer(Path(sys.argv[1]), (Path.home() / ".config/lyracord-qa/channel").read_text().strip(), sys.argv[2]))
except (AttributeError, KeyError, TypeError, ValueError, sqlite3.Error):
    # The error itself could show an id or a name.
    sys.exit("the client's store has an unexpected form")
