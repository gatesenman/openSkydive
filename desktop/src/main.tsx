import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ArrowDownRight, MousePointer2 } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { createRoot } from "react-dom/client";
import { resolveLanguage } from "./locale";
import { translate, translateIntent } from "./messages";
import { Workspace } from "./workspace";
import { loadSettings } from "./workspace-state";
import "./style.css";

const avatar = new URL("../icon.svg", import.meta.url).href;

type Scene = {
  id: string; intent: string; rect: [number, number, number, number];
  panel: [number, number, number, number];
  path: [[number, number], [number, number], [number, number]]; label_left: boolean;
  mark: "flight" | "replay" | "circle" | "arrow";
};

function Overlay() {
  const [scene, setScene] = useState<Scene>();
  useEffect(() => {
    document.documentElement.classList.add("overlay");
    const subscription = listen<Scene>("highlight", event => setScene(event.payload));
    const movement = listen<Scene["panel"]>("outline-mask", event =>
      setScene(previous => previous && { ...previous, panel: event.payload }));
    const clear = listen("clear-annotation", () =>
      setScene(previous => previous?.mark === "circle" || previous?.mark === "arrow" ? undefined : previous));
    const listeners = [subscription, movement, clear];
    void Promise.all(listeners).then(() => invoke("companion_ready")).catch(console.error);
    return () => { for (const listener of listeners) void listener.then(unlisten => unlisten()); };
  }, []);
  return scene ? <CompanionFlight key={scene.id} scene={scene} /> : null;
}

function CompanionFlight({ scene }: { scene: Scene }) {
  const language = resolveLanguage(loadSettings().language);
  const cursor = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = cursor.current;
    if (!node) return;
    let active = true;
    function arrive() {
      if (!active) return;
      active = false;
      void invoke("companion_arrived", { id: scene.id }).catch(console.error);
    }
    const animation = node.getAnimations()[0];
    if (!animation) {
      arrive();
      return;
    }
    void animation.finished.then(arrive, () => {});
    const fallback = window.setTimeout(() => {
      if (!active) return;
      node.style.animation = "none";
      arrive();
    }, 750);
    return () => {
      active = false;
      window.clearTimeout(fallback);
    };
  }, [scene.id]);
  const [left, top, width, height] = scene.rect.map(value => `${value * 100}%`);
  const [panelLeft, panelTop, panelRight, panelBottom] = scene.panel.map(value => `${value * 100}%`);
  const outlineMask = `polygon(evenodd, 0 0, 100% 0, 100% 100%, 0 100%, 0 0, ${panelLeft} ${panelTop}, ${panelRight} ${panelTop}, ${panelRight} ${panelBottom}, ${panelLeft} ${panelBottom}, ${panelLeft} ${panelTop}, 0 0)`;
  const [start, mid, end] = scene.path.map(point => point.map(value => `${value * 100}%`));
  const flight = {
    "--start-x": start[0], "--start-y": start[1],
    "--mid-x": mid[0], "--mid-y": mid[1],
    "--end-x": end[0], "--end-y": end[1],
  } as CSSProperties;
  return <div className="scene">
    <div style={{ position: "absolute", inset: 0, clipPath: outlineMask }}>
      {scene.mark === "arrow"
        ? <ArrowDownRight className="annotation-arrow" style={{ left, top }} role="img" aria-label={translate(language, "Arrow annotation")} />
        : <div className="outline" data-circle={scene.mark === "circle"} style={{ left, top, width, height }}
            role={scene.mark === "circle" ? "img" : undefined} aria-label={scene.mark === "circle" ? translate(language, "Circle annotation") : undefined} />}
    </div>
    {scene.mark === "flight" && <div className="scene-flight" style={flight} ref={cursor}>
      <MousePointer2 size={18} className="scene-pointer" aria-hidden />
      <div className="scene-buddy" data-left={scene.label_left}>
        <img src={avatar} alt="" />
        <span>{translateIntent(language, scene.intent)}</span>
      </div>
    </div>}
  </div>;
}

createRoot(document.getElementById("root")!).render(
  new URLSearchParams(location.search).has("overlay") ? <Overlay /> : <Workspace />,
);
