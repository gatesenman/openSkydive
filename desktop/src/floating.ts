import { availableMonitors, getCurrentWindow, PhysicalPosition, PhysicalSize, primaryMonitor, type Monitor } from "@tauri-apps/api/window";
import { useEffect, useRef, useState } from "react";

const positionKey = "openSkydive.position";
const chat = { width: 408, height: 640 };
const mini = { width: 224, height: 58 };
const dockMargin = 16;

type Point = { x: number; y: number };
type Size = { width: number; height: number };

function nearestMonitor(monitors: Monitor[], point: Point) {
  const distance = ({ workArea: { position, size } }: Monitor) => Math.hypot(
    Math.max(position.x - point.x, 0, point.x - position.x - size.width + 1),
    Math.max(position.y - point.y, 0, point.y - position.y - size.height + 1),
  );
  return monitors.reduce<Monitor | undefined>((best, candidate) =>
    !best || distance(candidate) < distance(best) ? candidate : best, undefined);
}

function placement(monitor: Monitor, size: Size, anchor?: Point, alignRight = false) {
  const { workArea: { position, size: area }, scaleFactor } = monitor;
  const axis = (origin: number, extent: number, logicalSize: number, desired?: number, right = false) => {
    const margin = Math.min(Math.round(dockMargin * scaleFactor), Math.floor((extent - 1) / 2));
    const length = Math.min(Math.round(logicalSize * scaleFactor), extent - margin * 2);
    const first = origin + margin;
    const last = origin + extent - margin - length;
    const point = desired === undefined ? (right ? last : Math.round((first + last) / 2))
      : Math.min(last, Math.max(first, desired - (right ? length : 0)));
    return [point, length];
  };
  const [x, width] = axis(position.x, area.width, size.width, anchor?.x, !anchor || alignRight);
  const [y, height] = axis(position.y, area.height, size.height, anchor?.y);
  return { x, y, width, height };
}

async function placeWindow(window: ReturnType<typeof getCurrentWindow>, bounds: ReturnType<typeof placement>) {
  const [position, size] = await Promise.all([window.outerPosition(), window.outerSize()]);
  if (size.width !== bounds.width || size.height !== bounds.height) {
    await window.setSize(new PhysicalSize(bounds.width, bounds.height));
  }
  if (position.x !== bounds.x || position.y !== bounds.y) {
    await window.setPosition(new PhysicalPosition(bounds.x, bounds.y));
  }
}

function readPosition(): { x: number; y: number } | null {
  try {
    const p = JSON.parse(localStorage.getItem(positionKey) ?? "null");
    return p && Number.isFinite(p.x) && Number.isFinite(p.y) ? p : null;
  } catch { return null; }
}

export function useFloatingWindow() {
  const [collapsed, setCollapsed] = useState(false);
  const [moving, setMoving] = useState(false);
  const compact = useRef(false);
  const placing = useRef(false);
  const api = getCurrentWindow();

  useEffect(() => {
    const window = getCurrentWindow();
    let timer: number | undefined;
    let disposed = false;
    async function clamp() {
      if (placing.current || disposed) return;
      placing.current = true;
      try {
        const [position, size, monitors] = await Promise.all([window.outerPosition(), window.outerSize(), availableMonitors()]);
        const monitor = nearestMonitor(monitors, { x: position.x + size.width / 2, y: position.y + size.height / 2 });
        if (!monitor || disposed) return;
        const bounds = placement(monitor, compact.current ? mini : chat, position);
        await placeWindow(window, bounds);
        if (!compact.current) savePosition(bounds);
      } finally { placing.current = false; }
    }
    const subscription = window.onMoved(() => {
      globalThis.clearTimeout(timer);
      timer = globalThis.setTimeout(() => void clamp().catch(console.error), 150);
    });
    async function place() {
      try {
        const [monitors, monitor] = await Promise.all([availableMonitors(), primaryMonitor()]);
        const saved = readPosition();
        const display = (saved && nearestMonitor(monitors, saved)) || monitor || monitors[0];
        if (display) await placeWindow(window, placement(display, chat, saved ?? undefined));
      } finally { await window.show(); }
    }
    void place().catch(console.error);
    return () => {
      disposed = true;
      globalThis.clearTimeout(timer);
      void subscription.then(unlisten => unlisten(), console.error);
    };
  }, []);

  async function toggle() {
    if (placing.current) return;
    placing.current = true;
    setMoving(true);
    try {
      const [position, size, monitors] = await Promise.all([api.outerPosition(), api.outerSize(), availableMonitors()]);
      const monitor = nearestMonitor(monitors, { x: position.x + size.width / 2, y: position.y + size.height / 2 });
      if (!monitor) return;
      const bounds = placement(monitor, collapsed ? chat : mini, { x: position.x + size.width, y: position.y }, true);
      await placeWindow(api, bounds);
      compact.current = !collapsed;
      if (collapsed) savePosition(bounds);
      setCollapsed(!collapsed);
    } catch (error) {
      console.error(error);
    } finally {
      placing.current = false;
      setMoving(false);
    }
  }
  return { collapsed, moving, toggle, drag: () => void api.startDragging().catch(console.error) };
}

function savePosition({ x, y }: Point) {
  try { localStorage.setItem(positionKey, JSON.stringify({ x, y })); } catch { /* storage is optional */ }
}
