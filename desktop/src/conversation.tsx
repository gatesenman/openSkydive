import {
  ArrowUpRight, Check, ChevronRight, CircleAlert, Clock3, Command, Eye, MousePointer2,
  ScanLine, Sparkles, Square, X,
} from "lucide-react";
import { useEffect, useState } from "react";
import { modes, statusMessage, type StepCard, type Turn } from "./workspace-state";
const avatar = new URL("../icon.svg", import.meta.url).href;

const suggestions = [
  { icon: ScanLine, title: "Find the editor", detail: "Highlight where to type", request: "show editor" },
  { icon: Command, title: "Try a desktop action", detail: "Type and select a line", request: "type and select hello" },
  { icon: Sparkles, title: "Run a calculation", detail: "Use the Calculator window", request: "compute 12+30" },
];

const badges = {
  pending: ["Approval needed", Clock3], running: ["Running", Clock3], preview: ["Preview", Eye], verified: ["Verified", Check],
  applied: ["Applied", Check], unverified: ["Unverified", CircleAlert], denied: ["Declined", X],
  stopped: ["Stopped", Square], done: ["Complete", Check], step_limit: ["Step limit", CircleAlert],
  error: ["Error", CircleAlert],
} as const;

export function Welcome({ target, demo, suggest }: {
  target?: string; demo: boolean; suggest: (request: string) => void;
}) {
  const scene = !target || !demo ? undefined : /calculator/i.test(target) ? "calculator" : /notepad/i.test(target) ? "editor" : undefined;
  const prompts = !demo ? [] : scene === "calculator" ? suggestions.slice(2) : scene === "editor" ? suggestions.slice(0, 2) : suggestions;
  return (
    <div className="welcome">
      <div className="welcome-mark" aria-hidden="true"><img src={avatar} alt="" /></div>
      <div className="welcome-label" title={target}>{target ?? "YOUR DESKTOP COPILOT"}</div>
      <h1>{scene === "calculator" ? "Let’s run the numbers." : scene === "editor" ? "Let’s work on your draft." : "What are we working on?"}</h1>
      <p>{target ? "Ask for direction, a preview, or help acting in this window." : "Choose a window, describe a task, and follow along."}<br />Risky actions ask first.</p>
      <div className="suggestions">
        {prompts.map(({ icon: Icon, title, detail, request }) =>
          <button type="button" className="suggestion" key={request} onClick={() => suggest(request)}>
            <Icon size={16} className="accent" /><ArrowUpRight size={13} className="suggestion-arrow" />
            <strong>{title}</strong><span>{detail}</span>
          </button>,
        )}
      </div>
    </div>
  );
}

function StepDetails({ step, busy, actionable, decide }: {
  step: StepCard; busy: boolean; actionable: boolean; decide: (id: string, accept: boolean) => void;
}) {
  const { proposal, status } = step;
  const [label, Icon] = badges[status];
  const text = proposal.action.kind === "type_text" || proposal.action.kind === "set_value"
    ? proposal.action.text : null;
  const deadline = status === "pending" && actionable ? step.approvalDeadline : undefined;
  const [now, setNow] = useState(() => performance.now());
  useEffect(() => {
    if (deadline === undefined) return;
    setNow(performance.now());
    const timer = window.setInterval(() => {
      const current = performance.now();
      setNow(current);
      if (current >= deadline) window.clearInterval(timer);
    }, 200);
    return () => window.clearInterval(timer);
  }, [deadline]);
  const seconds = deadline === undefined ? undefined : Math.max(0, Math.ceil((deadline - now) / 1000));
  return (
    <article className="step-card" data-status={status}>
      <div className="flex items-center justify-between gap-2">
        <span className="step-index"><span>{String(step.number).padStart(2, "0")}</span> Step {step.number}</span>
        <span className="badge" data-status={status}><Icon size={13} /> {label}</span>
      </div>
      <div className="step-body">
        <div className="min-w-0 grow">
          <h3>{proposal.action.intent}</h3>
          <div className="action-meta"><MousePointer2 size={13} /> {step.element ?? "Selected window"}
            <ChevronRight size={12} /><span>{proposal.action.kind.replaceAll("_", " ")}</span></div>
          {text !== null && <blockquote>{text}</blockquote>}
        </div>
        {step.thumbnail && <figure className="observation">
          <img src={`data:image/jpeg;base64,${step.thumbnail}`} alt="Observation of the selected window" />
          <figcaption><ScanLine size={11} /> {["applied", "verified"].includes(status) ? "After action" : "Observation"}</figcaption>
        </figure>}
      </div>
      {status === "pending" && actionable
        ? <div className="step-footer">
          <span className="approval-countdown" role="timer">
            <Clock3 size={12} aria-hidden />
            {seconds === 0 ? "Approval expired" : seconds === undefined
              ? "Approval required" : `Approval expires in ${seconds}s`}
          </span>
          <div className="flex items-center gap-2">
            <button type="button" className="button secondary" disabled={busy} onClick={() => decide(proposal.id, false)}>Reject</button>
            <button type="button" className="button primary" disabled={busy || seconds === 0} onClick={() => decide(proposal.id, true)}><Check size={15} /> Approve</button>
          </div>
        </div>
        : status !== "pending" && status !== "running" && status !== "error" &&
          <div className="step-footer"><span>{statusMessage[status]}</span></div>}
    </article>
  );
}

export function Conversation({ turn, busy, active, decide }: {
  turn: Turn; busy: boolean; active: boolean; decide: (id: string, accept: boolean) => void;
}) {
  return (
    <section className="turn">
      <div className="user-message">{turn.request}</div>
      <div className="assistant">
        <div className="assistant-mark" aria-hidden="true"><img src={avatar} alt="" /></div>
        <div className="assistant-content">
          <div className="assistant-heading"><strong>openSkydive</strong><span>{modes.find(([mode]) => mode === turn.mode)?.[1]} · {turn.target}</span></div>
          <div className="step-list" aria-live="polite">
            {turn.steps.map(step => <StepDetails key={step.proposal.id} step={step} busy={busy} actionable={active} decide={decide} />)}
            {busy && <p className="working"><span /> {turn.steps.length ? "Working on this step…" : "Observing the selected window…"}</p>}
            {turn.result && (turn.result.status !== "preview" || !turn.steps.length) && <p className="turn-result" data-status={turn.result.status}>
              {turn.result.status === "done" ? <Check size={15} /> : <CircleAlert size={15} />}
              {turn.result.text}
            </p>}
          </div>
        </div>
      </div>
    </section>
  );
}
