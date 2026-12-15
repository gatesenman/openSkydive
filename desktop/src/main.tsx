import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { Workspace } from "./workspace";
import "./style.css";

function Overlay() {
  const [intent, setIntent] = useState("");
  useEffect(() => {
    document.documentElement.classList.add("overlay");
    const subscription = listen<string>("highlight", event => setIntent(event.payload));
    return () => { void subscription.then(unlisten => unlisten()); };
  }, []);
  return <div className="outline">{intent && <span>{intent}</span>}</div>;
}

createRoot(document.getElementById("root")!).render(
  new URLSearchParams(location.search).has("overlay") ? <Overlay /> : <Workspace />,
);
