import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import type { Settings } from "./workspace-state";

type VoiceState = "starting" | "listening" | "partial" | "intent" | "transcribing" | "final" | "error";
type VoiceUpdate = { id: number; state: VoiceState; text: string };

export function useVoice(settings: Settings, enabled: boolean, offline: boolean, ready: boolean, draft: (text: string) => void, submit: (text: string, capture: number) => void, notice: (text: string) => void) {
  const current = useRef<{ id: number; released: boolean; submitted?: string }>(undefined);
  const serial = useRef(0);
  const [state, setState] = useState<VoiceState>();
  const [transcript, setTranscript] = useState("");
  const [level, setLevel] = useState(0);
  const handlers = useRef({ start, finish, update });
  handlers.current = { start, finish, update };

  function start() {
    if (!enabled || current.current) return;
    if (offline && !ready) { notice("Download the offline voice model in Settings."); return; }
    const id = ++serial.current;
    current.current = { id, released: false };
    setTranscript("");
    setState("starting");
    void invoke("voice_start", { settings, id, offline }).then(() => {
      if (current.current?.id === id && current.current.released) return invoke("voice_finish", { id });
    }).catch(error => update({ id, state: "error", text: String(error) }));
  }

  function finish() {
    const capture = current.current;
    if (!capture || capture.released) return;
    capture.released = true;
    setState("transcribing");
    void invoke("voice_finish", { id: capture.id }).catch(error =>
      update({ id: capture.id, state: "error", text: String(error) }));
  }

  function update(message: VoiceUpdate) {
    const capture = current.current;
    if (capture?.id !== message.id) return;
    if (message.state === "error" || message.state === "final") {
      current.current = undefined;
      setState(undefined);
      setLevel(0);
      if (message.state === "error") notice(message.text);
      else if (capture.submitted) {
        if (message.text && message.text !== capture.submitted) {
          draft(message.text);
          notice("An early request was already submitted. Review the final transcript before sending it.");
        }
      }
      else if (message.text) {
        setTranscript(message.text);
        submit(message.text, capture.id);
      }
      else notice("No speech detected.");
      return;
    }
    if (capture.released && message.state !== "transcribing") return;
    if (message.state === "intent") {
      setTranscript(message.text);
      if (!capture.submitted) {
        capture.submitted = message.text;
        submit(message.text, capture.id);
      }
      return;
    }
    setState(message.state);
    if (message.state === "partial") setTranscript(message.text);
  }

  useEffect(() => {
    const events = [
      listen<VoiceUpdate>("voice-update", event => handlers.current.update(event.payload)),
      listen<boolean>("voice-hotkey", event => event.payload ? handlers.current.start() : handlers.current.finish()),
      listen<{ id: number; level: number }>("voice-level", ({ payload }) => {
        if (current.current?.id === payload.id && !current.current.released) setLevel(payload.level);
      }),
      listen("task-stopped", () => {
        current.current = undefined;
        setState(undefined);
        setLevel(0);
      }),
    ];
    return () => { for (const event of events) void event.then(unlisten => unlisten()); };
  }, []);

  return { state, start, finish, transcript, level };
}
