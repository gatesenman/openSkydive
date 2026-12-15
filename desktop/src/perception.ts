import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

export function usePerception(target: string, onError: (message: string) => void) {
  const [enabled, setEnabled] = useState(false);
  const [frame, setFrame] = useState<string>();
  useEffect(() => {
    if (!enabled || !target) return;
    let cancelled = false;
    let generation: number | undefined;
    let timer: number | undefined;

    async function poll() {
      try {
        const image = await invoke<string | null>("next_watching_frame", { generation });
        if (cancelled) return;
        if (image) setFrame(image);
        timer = window.setTimeout(() => void poll(), 250);
      } catch (error) {
        if (!cancelled) {
          stop();
          onError(String(error));
        }
      }
    }

    void invoke<number>("start_watching", { target }).then(id => {
      generation = id;
      if (cancelled) void invoke("stop_watching", { generation }).catch(console.error);
      else void poll();
    }, error => {
      if (!cancelled) {
        stop();
        onError(String(error));
      }
    });

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      if (generation !== undefined) void invoke("stop_watching", { generation }).catch(console.error);
    };
  }, [enabled, target, onError]);

  function stop() {
    setEnabled(false);
    setFrame(undefined);
  }

  return { enabled, frame, start: () => setEnabled(true), stop };
}
