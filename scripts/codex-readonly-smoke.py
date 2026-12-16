"""Verify the installed Codex app-server controls without credentials or a model turn."""

import argparse
import json
import os
from pathlib import Path
from queue import Queue
import subprocess
import tempfile
from threading import Thread
from time import monotonic


DISABLED = (
    "shell_tool", "unified_exec", "apps", "plugins", "browser_use",
    "browser_use_external", "computer_use", "in_app_browser",
    "multi_agent", "skill_mcp_dependency_install",
)


def verify(binary):
    if not binary.is_absolute() or not binary.is_file():
        raise ValueError("Supply the absolute path to the installed Codex executable")
    args = [
        str(binary), "-s", "read-only", "-a", "never",
        "-c", 'web_search="disabled"', "app-server", "--stdio",
        *(flag for feature in DISABLED for flag in ("--disable", feature)),
    ]
    with tempfile.TemporaryDirectory(prefix="openskydive-codex-probe-") as folder:
        env = {key: os.environ[key] for key in ("SYSTEMROOT", "WINDIR", "TEMP", "TMP")
               if key in os.environ}
        env.update(CODEX_HOME=folder, HOME=folder, USERPROFILE=folder)
        with subprocess.Popen(args, cwd=folder, env=env, text=True, encoding="utf-8",
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL) as process:
            messages = Queue(maxsize=32)

            def read():
                try:
                    while line := process.stdout.readline(256 * 1024):
                        messages.put_nowait(json.loads(line))
                except (ValueError, OSError):
                    pass
                finally:
                    process.stdout.close()
                    if not messages.full():
                        messages.put_nowait(None)

            reader = Thread(target=read, daemon=True)
            reader.start()

            def send(method, params, request_id=None):
                message = {"jsonrpc": "2.0", "method": method, "params": params}
                if request_id is not None:
                    message["id"] = request_id
                process.stdin.write(json.dumps(message) + "\n")
                process.stdin.flush()
                if request_id is None:
                    return None
                deadline = monotonic() + 10
                while monotonic() < deadline:
                    reply = messages.get(timeout=max(0, deadline - monotonic()))
                    if reply is None:
                        break
                    if reply.get("id") == request_id and "result" in reply:
                        return reply["result"]
                    if "id" in reply:
                        break
                raise RuntimeError(f"Codex did not accept {method}")

            try:
                send("initialize", {"clientInfo": {
                    "name": "openskydive_smoke", "version": "0.1.0"
                }}, 1)
                send("initialized", {})
                servers = send("mcpServerStatus/list", {}, 2)
                if servers.get("data") != [] or servers.get("nextCursor") is not None:
                    raise RuntimeError("Codex listed an MCP server or additional pages")
                result = send("thread/start", {
                    "cwd": folder, "ephemeral": True, "sandbox": "read-only",
                    "approvalPolicy": "never",
                }, 3)
                if (result["thread"].get("ephemeral") is not True
                    or result["thread"].get("path") is not None
                    or result.get("approvalPolicy") != "never"
                    or result.get("sandbox") != {"type": "readOnly", "networkAccess": False}):
                    raise RuntimeError("Codex did not report the requested thread policy")
                print("Codex app-server: ephemeral read-only thread, no approvals, no sandbox network, zero MCP servers; no turn started")
            finally:
                process.kill()
                reader.join(timeout=2)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    verify(parser.parse_args().binary)
