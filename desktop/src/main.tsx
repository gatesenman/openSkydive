import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { Workspace } from "./workspace";
import "./style.css";

const avatar = new URL("../icon.svg", import.meta.url).href;

type Scene = { id: string; intent: string; rect: [number, number, number, number]; label_above: boolean };

function Overlay() {
  const [scene, setScene] = useState<Scene>();
  useEffect(() => {
    document.documentElement.classList.add("overlay");
    const subscription = listen<Scene>("highlight", event => setScene(event.payload));
    return () => { void subscription.then(unlisten => unlisten()); };
  }, []);
  if (!scene) return null;
  const [left, top, width, height] = scene.rect.map(value => `${value * 100}%`);
  return <div className="scene" key={scene.id}>
    <div className="outline" style={{ left, top, width, height }} />
    <div className="scene-buddy" data-above={scene.label_above} style={scene.label_above ? { top } : { top: height }}>
      <img src={avatar} alt="" />
      <span>{scene.intent}</span>
    </div>
  </div>;
}

createRoot(document.getElementById("root")!).render(
  new URLSearchParams(location.search).has("overlay") ? <Overlay /> : <Workspace />,
);
