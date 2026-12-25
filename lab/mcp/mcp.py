#!/usr/bin/env python3
"""One call to Vox Nubis's MCP server, as an AI agent makes it (SPEC.md, "Vox Nubis for AI agents").

    python3 -I mcp.py [OPTIONS] COMMAND [JSON_ARGUMENTS] [+ COMMAND [JSON_ARGUMENTS] ...]

    COMMAND    discover (the server's card), tools (what it offers), or a tool's name; several, joined by `+`,
               go over one connection, as an agent's calls do
    --binary PATH   start PATH --mcp and talk through it (default: vox-nubis on the PATH; a Mac .app works)
    --socket PATH   talk to the app's socket itself
    --legacy        say hello the 2025-11-25 way (initialize) instead of the stateless 2026-07-28 way
    --client NAME   the name the activity list shows (default vox-lab)
    --out DIR       where pictures go (default /tmp); each is printed as `image PATH`

Stdlib alone, so it runs as it is on the GNOME VM and the macOS test VM (lab/mcp/call.sh copies it there). Prints the
text each call answers and exits 1 when the server failed or refused one.
"""
import base64
import json
import pathlib
import socket
import subprocess
import sys
import time

MODERN = "2026-07-28"
LEGACY = "2025-11-25"


class Server:
    def __init__(self, binary, socket_path):
        self.process = None
        if socket_path:
            connection = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            connection.connect(socket_path)
            self.reader = connection.makefile("r", encoding="utf-8")
            self.writer = connection.makefile("w", encoding="utf-8")
            self.connection = connection
        else:
            if binary.endswith(".app"):
                # A Mac app: its program, the one file in Contents/MacOS that is not a library.
                binary = str(next(path for path in pathlib.Path(binary, "Contents", "MacOS").iterdir()
                                  if path.is_file() and path.suffix != ".dylib"))
            self.process = subprocess.Popen([binary, "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                            text=True, bufsize=1)
            self.reader, self.writer = self.process.stdout, self.process.stdin

    def send(self, message):
        self.writer.write(json.dumps(message) + "\n")
        self.writer.flush()

    def answer(self, request_id):
        for line in self.reader:
            message = json.loads(line)
            if message.get("id") == request_id:
                return message
        ended = self.process.wait() if self.process else "closed"
        sys.exit(f"the server ended ({ended})")

    def close(self):
        if self.process:
            self.process.stdin.close()
            self.process.wait(timeout=10)
        else:
            self.connection.close()


def main():
    arguments = sys.argv[1:]
    options = {"--binary": "vox-nubis", "--socket": None, "--client": "vox-lab", "--out": "/tmp"}
    legacy = False
    words = []
    while arguments:
        word = arguments.pop(0)
        if word == "--legacy":
            legacy = True
        elif word in options:
            options[word] = arguments.pop(0)
        else:
            words.append(word)
    if not words:
        sys.exit(__doc__)
    # Calls joined by `+` go over one connection, as an agent's do.
    calls = [[]]
    for word in words:
        if word == "+":
            calls.append([])
        else:
            calls[-1].append(word)
    server = Server(options["--binary"], options["--socket"])
    client = {"name": options["--client"], "version": "1"}
    meta = {}
    if legacy:
        server.send({"jsonrpc": "2.0", "id": 0, "method": "initialize",
                     "params": {"protocolVersion": LEGACY, "capabilities": {}, "clientInfo": client}})
        hello = server.answer(0)
        if "error" in hello:
            sys.exit(f"error: {hello['error'].get('message')}")
        server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    else:
        meta = {"_meta": {"io.modelcontextprotocol/protocolVersion": MODERN,
                          "io.modelcontextprotocol/clientInfo": client,
                          "io.modelcontextprotocol/clientCapabilities": {}}}
    failed = False
    for number, call in enumerate(calls, start=1):
        if call:
            failed = one(server, number, call, meta, options["--out"]) or failed
    server.close()
    if failed:
        sys.exit(1)


def one(server, request_id, call, meta, out):
    """Makes one call and prints its answer; true when the server failed or refused it."""
    command = call[0]
    arguments = json.loads(call[1]) if len(call) > 1 else {}
    if command == "discover":
        server.send({"jsonrpc": "2.0", "id": request_id, "method": "server/discover", "params": dict(meta)})
        print(json.dumps(server.answer(request_id), indent=2))
        return False
    if command == "tools":
        server.send({"jsonrpc": "2.0", "id": request_id, "method": "tools/list", "params": dict(meta)})
        reply = server.answer(request_id)
        if "error" in reply:
            print(f"error: {reply['error'].get('message')}")
            return True
        for tool in reply["result"]["tools"]:
            print(f"{tool['name']}: {tool.get('description', '')}")
        return False
    server.send({"jsonrpc": "2.0", "id": request_id, "method": "tools/call",
                 "params": {"name": command, "arguments": arguments, **meta}})
    reply = server.answer(request_id)
    if "error" in reply:
        print(f"error: {reply['error'].get('message')}")
        return True
    stamp = time.strftime("%H%M%S")
    for number, content in enumerate(reply["result"].get("content", [])):
        if content.get("type") == "image":
            path = pathlib.Path(out, f"vox-mcp-{stamp}-{request_id}-{number}.png")
            path.write_bytes(base64.b64decode(content["data"]))
            print(f"image {path}")
        else:
            print(content.get("text", ""))
    return bool(reply["result"].get("isError"))

if __name__ == "__main__":
    main()
