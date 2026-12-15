import { availableMonitors, getCurrentWindow, LogicalSize, PhysicalPosition, primaryMonitor } from "@tauri-apps/api/window";
import { useEffect, useRef, useState } from "react";

const positionKey = "openSkydive.position";
const chat = { width: 408, height: 640 };
const mini = { width: 224, height: 58 };

function readPosition(): { x: number; y: number } | null {
  try {
    const p = JSON.parse(localStorage.getItem(positionKey) ?? "null");
    return p && Number.isFinite(p.x) && Number.isFinite(p.y) ? p : null;
  } catch { return null; }
}

export function useFloatingWindow() {
  const [collapsed, setCollapsed] = useState(false);
  const [moving, setMoving] = useState(false);
  const shrinking = useRef(false);
  const api = getCurrentWindow();

  useEffect(() => {
    const window = getCurrentWindow();
    const subscription = window.onMoved(({ payload }) => {
      if (!shrinking.current) {
        try { localStorage.setItem(positionKey, JSON.stringify(payload)); } catch { /* storage is optional */ }
      }
    });
    async function place() {
      try {
        const [monitors, monitor] = await Promise.all([availableMonitors(), primaryMonitor()]);
        const saved = readPosition();
        const fit = saved && monitors.some(({ workArea: { position, size }, scaleFactor }) =>
          saved.x >= position.x && saved.y >= position.y &&
          saved.x + chat.width * scaleFactor <= position.x + size.width &&
          saved.y + chat.height * scaleFactor <= position.y + size.height);
        if (fit && saved) await window.setPosition(new PhysicalPosition(saved.x, saved.y));
        else if (monitor) {
          const { workArea: { position, size }, scaleFactor } = monitor;
          await window.setPosition(new PhysicalPosition(
            Math.max(position.x, position.x + size.width - Math.round((chat.width + 12) * scaleFactor)),
            position.y + Math.max(0, Math.round((size.height - chat.height * scaleFactor) / 2)),
          ));
        }
      } finally { await window.show(); }
    }
    void place().catch(console.error);
    return () => { void subscription.then(unlisten => unlisten(), console.error); };
  }, []);

  async function toggle() {
    if (moving) return;
    setMoving(true);
    try {
      const [position, scale] = await Promise.all([api.outerPosition(), api.scaleFactor()]);
      const shift = Math.round((chat.width - mini.width) * scale);
      if (!collapsed) {
        shrinking.current = true;
        await api.setSize(new LogicalSize(mini.width, mini.height));
        await api.setPosition(new PhysicalPosition(position.x + shift, position.y));
      } else {
        const monitors = await availableMonitors();
        const area = monitors.find(({ workArea: { position: origin, size } }) =>
          position.x >= origin.x && position.y >= origin.y &&
          position.x < origin.x + size.width && position.y < origin.y + size.height)?.workArea;
        const x = Math.max(area?.position.x ?? position.x - shift, position.x - shift);
        const y = area ? Math.max(area.position.y, Math.min(position.y, area.position.y + area.size.height - Math.round(chat.height * scale))) : position.y;
        await api.setPosition(new PhysicalPosition(x, y));
        await api.setSize(new LogicalSize(chat.width, chat.height));
        shrinking.current = false;
        try { localStorage.setItem(positionKey, JSON.stringify({ x, y })); } catch { /* storage is optional */ }
      }
      setCollapsed(!collapsed);
    } catch (error) {
      shrinking.current = collapsed;
      console.error(error);
    } finally { setMoving(false); }
  }
  return { collapsed, moving, toggle, drag: () => void api.startDragging().catch(console.error) };
}
