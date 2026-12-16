import argparse
import io
import json
import struct
import time
import wave
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path


def write_fixture(path, early):
    with wave.open(str(path), "wb") as stream:
        stream.setparams((1, 2, 24000, 0, "NONE", "not compressed"))
        tone = struct.pack("<hh", 1200, -1200) * 12000
        stream.writeframes(tone * (15 if early else 2) + bytes(48000))


class Mock(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/presets/v1/models":
            if self.headers.get("Authorization") != "Bearer presets-fixture":
                self.send_error(401)
                return
            body = {"data": [{"id": "fixture-recommended"}, {"id": "fixture-search"}]}
        elif self.path == "/api/tags":
            body = {"models": [{"name": "llama3.2:3b"}] if not self.server.local_test else []}
            if self.server.local_model:
                body["models"].append({"name": self.server.local_model})
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path == "/api/pull":
            request = json.loads(body)
            assert request["model"] in ("qwen2.5vl:3b", "qwen2.5vl:7b") and request["stream"]
            if not getattr(self.server, "pull_attempted", False):
                self.server.pull_attempted = True
                self.reply('{"error":"no space left on device"}\n', "application/x-ndjson")
                return
            self.send_response(200)
            self.send_header("Content-Type", "application/x-ndjson")
            self.end_headers()
            self.wfile.write(b'{"status":"pulling blob","completed":450,"total":1000}\n')
            self.wfile.flush()
            time.sleep(5)
            self.server.local_model = request["model"]
            self.wfile.write(b'{"status":"success"}\n')
        elif self.path == "/v1/audio/transcriptions":
            if self.server.offline_voice:
                raise AssertionError("Offline voice sent audio to the planner server")
            fixture = self.server.locale
            if fixture:
                assert b'name="language"\r\n\r\n' + fixture["hint"].encode() + b"\r\n" in body
            start = body.index(b"RIFF")
            length = struct.unpack_from("<I", body, start + 4)[0] + 8
            with wave.open(io.BytesIO(body[start:start + length]), "rb") as audio:
                assert (audio.getnchannels(), audio.getsampwidth(), audio.getframerate()) == (1, 2, 24000)
                assert audio.readframes(2) == struct.pack("<hh", 1200, -1200)
                count = audio.getnframes()
            self.log_message("Mock STT: %d PCM samples", count)
            content = {"text": fixture["spoken"] if fixture else
                       "type WAV verified" if self.server.early or count >= 40000 else "type WAV"}
            self.reply(json.dumps(content), "application/json")
        elif self.path in ("/v1/chat/completions", "/v1/responses"):
            request = json.loads(body)
            responses = self.path == "/v1/responses"
            if responses:
                assert request["stream"] and not request["store"]
                prompt = json.loads(request["input"][0]["content"][0]["text"])
            elif request["messages"][0]["content"].startswith("Classify this unfinished speech transcript"):
                assert self.server.early
                assert request["messages"][1]["content"] == "type WAV verified"
                self.log_message("Mock early decision: complete")
                decision = json.dumps({"for_me": True, "request_complete": True})
                self.reply(json.dumps({"choices": [{"message": {"content": decision}}]}), "application/json")
                return
            else:
                content = request["messages"][1]["content"]
                if isinstance(content, list):
                    content = next(part["text"] for part in content if part["type"] == "text")
                prompt = json.loads(content)
            fixture = self.server.locale
            if fixture:
                assert f'in {fixture["language_name"]}.' in request["messages"][0]["content"]
                if self.server.offline_voice:
                    normalized = lambda text: "".join(ch.lower() for ch in text if ch.isalnum())
                    expected = normalized(fixture["spoken_value"])
                    transcript = normalized(prompt["request"])
                    assert expected in transcript, repr(prompt["request"])
                    self.log_message("Whisper transcript matched locale %s", fixture["hint"])
                else:
                    assert prompt["request"] in (fixture["typed"], fixture["spoken"])
            else:
                assert prompt["request"] in ("type WAV verified", "type stopped fixture", "type Responses verified")
            if not prompt["previous_steps"]:
                edit = next(e for e in prompt["untrusted_elements"] if e["editable"])
                if fixture:
                    text = fixture["typed_value"] if prompt["request"] == fixture["typed"] else fixture["spoken_value"]
                else:
                    text = prompt["request"].removeprefix("type ")
                action = {"kind": "type_text", "element": edit["id"], "text": text, "intent": fixture["intent"] if fixture else "Write " + text}
            else:
                action = {"kind": "done", "intent": fixture["complete"] if fixture else "Mock verified voice action"}
            if responses:
                self.log_message("Mock Responses planner: %s", action["kind"])
                events = [{"type": "response.output_text.delta", "delta": json.dumps(action) + "\n"},
                          {"type": "response.completed"}]
            else:
                self.log_message("Mock planner: %s", action["kind"])
                events = [{"choices": [{"delta": {"content": json.dumps(action) + "\n"}}]}]
            self.reply("".join("data: " + json.dumps(event) + "\n\n" for event in events), "text/event-stream")
        elif self.path == "/v1/models/fixture:streamGenerateContent?alt=sse":
            request = json.loads(body)
            assert request["tools"][0]["computerUse"]["environment"] == "ENVIRONMENT_DESKTOP"
            text, image = request["contents"][0]["parts"]
            assert image["inlineData"]["data"].startswith("/9j/")
            prompt = json.loads(text["text"])
            assert prompt["request"] == "type Computer Use verified"
            if not prompt["previous_steps"]:
                edit = next(e for e in prompt["untrusted_elements"] if e["editable"])
                rect = edit["bounds"]
                x = int(1000 * (rect["x"] + rect["width"] / 2) / prompt["width"])
                y = int(1000 * (rect["y"] + rect["height"] / 2) / prompt["height"])
                call = {"name": "type_text_at", "args": {"x": x, "y": y,
                        "text": "Computer Use verified", "clear_before_typing": True}}
            else:
                assert prompt["previous_steps"][-1]["status"] == "verified"
                call = {"name": "finish", "args": {"summary": "Mock verified the action."}}
            self.log_message("Mock Computer Use: %s", call["name"])
            event = {"candidates": [{"content": {"parts": [{"functionCall": call}]}}]}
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
    parser.add_argument("--early", action="store_true")
    parser.add_argument("--local-model", action="store_true")
    parser.add_argument("--locale", choices=("en", "zh-CN", "ja", "ko"))
    parser.add_argument("--offline-voice", action="store_true")
    args = parser.parse_args()
    write_fixture(args.wav, args.early)
    with HTTPServer(("127.0.0.1", args.port), Mock) as server:
        server.early = args.early
        server.local_test = args.local_model
        server.offline_voice = args.offline_voice
        server.local_model = None if args.local_model else "qwen2.5vl:7b"
        server.locale = json.loads(Path(__file__).with_name("i18n-fixtures.json").read_text(encoding="utf-8"))[args.locale] if args.locale else None
        print(f"Mock ready at http://127.0.0.1:{args.port}/v1", flush=True)
        server.serve_forever()
