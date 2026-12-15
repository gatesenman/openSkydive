import argparse
import io
import json
import struct
import wave
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path


def write_fixture(path):
    with wave.open(str(path), "wb") as stream:
        stream.setparams((1, 2, 24000, 0, "NONE", "not compressed"))
        tone = struct.pack("<hh", 1200, -1200) * 12000
        stream.writeframes(tone * 2 + bytes(48000))


class Mock(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path == "/v1/audio/transcriptions":
            start = body.index(b"RIFF")
            length = struct.unpack_from("<I", body, start + 4)[0] + 8
            with wave.open(io.BytesIO(body[start:start + length]), "rb") as audio:
                assert (audio.getnchannels(), audio.getsampwidth(), audio.getframerate()) == (1, 2, 24000)
                assert audio.readframes(2) == struct.pack("<hh", 1200, -1200)
                count = audio.getnframes()
            self.log_message("Mock STT: %d PCM samples", count)
            content = {"text": "type WAV verified" if count >= 40000 else "type WAV"}
            self.reply(json.dumps(content), "application/json")
        elif self.path == "/v1/chat/completions":
            prompt = json.loads(json.loads(body)["messages"][1]["content"])
            assert prompt["request"] in ("type WAV verified", "type stopped fixture")
            if not prompt["previous_steps"]:
                edit = next(e for e in prompt["untrusted_elements"] if e["editable"])
                text = prompt["request"].removeprefix("type ")
                action = {"kind": "type_text", "element": edit["id"], "text": text, "intent": "Write " + text}
            else:
                action = {"kind": "done", "intent": "Mock verified voice action"}
            self.log_message("Mock planner: %s", action["kind"])
            event = {"choices": [{"delta": {"content": json.dumps(action) + "\n"}}]}
            self.reply("data: " + json.dumps(event) + "\n\n", "text/event-stream")
        else:
            self.send_error(404)

    def reply(self, text, content_type):
        data = text.encode()
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("wav", type=Path)
    parser.add_argument("--port", type=int, default=8775)
    args = parser.parse_args()
    write_fixture(args.wav)
    with HTTPServer(("127.0.0.1", args.port), Mock) as server:
        print(f"Mock ready at http://127.0.0.1:{args.port}/v1", flush=True)
        server.serve_forever()
