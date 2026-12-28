import { explain } from "./act";
import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { DrillVoiceRecorded, DrillVoiceReply } from "./api";
import { keepDates, withCode } from "./text";
import { useData } from "./useData";
import { Section, State } from "./views";

// Voice practice (#56): the browser reads the question aloud (speechSynthesis, on this device),
// records the answer (MediaRecorder), and the careerbrew server transcribes it locally and grades it.
// The typed box is the fallback when there is no microphone or no speech-to-text engine.
// The keyword grade is only a proposal (#770): the person ticks what they really said, and
// only "Record grade" saves the attempt to the review schedule.

function toBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).split(",", 2)[1] ?? "");
    r.onerror = () => reject(r.error ?? new Error("could not read the recording"));
    r.readAsDataURL(blob);
  });
}

export function VoicePractice() {
  const q = useData(api.drill);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [recording, setRecording] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [reply, setReply] = useState<DrillVoiceReply | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const [recorded, setRecorded] = useState<DrillVoiceRecorded | null>(null);
  const [saving, setSaving] = useState(false);
  const rec = useRef<MediaRecorder | null>(null);
  const starting = useRef(false);
  const onPage = useRef(true);
  // Leaving the page turns the microphone off and grades nothing.
  useEffect(() => {
    onPage.current = true;
    return () => {
      onPage.current = false;
      const r = rec.current;
      if (!r) return;
      r.onstop = null;
      if (r.state !== "inactive") r.stop();
      r.stream.getTracks().forEach((t) => t.stop());
    };
  }, []);
  const canSpeak = typeof window !== "undefined" && "speechSynthesis" in window;
  const canRecord = typeof navigator !== "undefined" && !!navigator.mediaDevices?.getUserMedia && typeof MediaRecorder !== "undefined";

  const grade = async (item: string, body: { text?: string; audio?: string; mime?: string }) => {
    setBusy(true); setError(null);
    try { const r = await api.drillVoice({ item, ...body }); setReply(r); setChosen(r.met); setRecorded(null); setText(""); }
    catch (e) { setError(explain(e)); }
    finally { setBusy(false); }
  };

  const confirm = async (r: DrillVoiceReply) => {
    setSaving(true); setError(null);
    try { setRecorded(await api.drillVoiceConfirm({ item: r.item, met: chosen, source: r.source })); }
    catch (e) { setError(explain(e)); }
    finally { setSaving(false); }
  };

  const next = () => { setReply(null); setRecorded(null); setChosen([]); q.reload(); };
  const toggle = (id: string, on: boolean) => setChosen((c) => on ? [...c.filter((x) => x !== id), id] : c.filter((x) => x !== id));

  const toggleRecord = async (item: string) => {
    if (recording && rec.current) { rec.current.stop(); return; }
    if (starting.current) return; // one recording, even on a double click
    starting.current = true;
    setError(null);
    let stream: MediaStream | undefined;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      if (!onPage.current) { stream.getTracks().forEach((t) => t.stop()); return; }
      const heard = stream;
      const r = new MediaRecorder(heard);
      const chunks: Blob[] = [];
      r.ondataavailable = (e) => chunks.push(e.data);
      r.onstop = async () => {
        heard.getTracks().forEach((t) => t.stop());
        rec.current = null;
        setRecording(false);
        const blob = new Blob(chunks, { type: r.mimeType || "audio/webm" });
        await grade(item, { audio: await toBase64(blob), mime: blob.type });
      };
      rec.current = r; r.start(); setRecording(true);
    } catch (e) {
      stream?.getTracks().forEach((t) => t.stop()); // the recorder could not start
      rec.current = null;
      setError(`Microphone not available (${e instanceof Error ? e.message : String(e)}). Type your answer instead.`);
    }
    finally { starting.current = false; }
  };

  return (
    <Section title="Practice by voice" block="voice">
      <State q={q} label="a practice question">
        {(d) => !d.item ? <p className="empty">Nothing due. Come back when reviews are due.</p> : (
          <div className="stack">
            <p><span className="tag">{d.item.topic_label ?? d.item.topic}</span> {d.item.prompt}</p>
            <ul className="list small" aria-label="Rubric">{d.criteria.map((c) => <li key={c.id}>{c.text}</li>)}</ul>
            <p className="chips">
              {canSpeak && <button type="button" onClick={() => { window.speechSynthesis.cancel(); window.speechSynthesis.speak(new SpeechSynthesisUtterance(d.item!.prompt)); }}>Read question aloud</button>}
              {d.stt && canRecord && <button type="button" disabled={busy} onClick={() => void toggleRecord(d.item!.id)}>{recording ? "Stop and grade" : "Record answer"}</button>}
            </p>
            {!d.stt && <p className="small muted">Speech-to-text is not set up. It runs only on this machine: install whisper.cpp, then run <code>careerbrew config set stt_model &lt;model file&gt;</code>. Until then, type your answer.</p>}
            <form onSubmit={(e) => { e.preventDefault(); if (text.trim()) void grade(d.item!.id, { text }); }}>
              <textarea aria-label="Typed answer" rows={4} value={text} onChange={(e) => setText(e.target.value)} placeholder="Or type your answer" />
              <button type="submit" disabled={busy || !text.trim()}>Grade typed answer</button>
              {busy && <span className="muted small working" aria-live="polite">Grading…</span>}
            </form>
            {error && <p className="callout callout-error" role="alert">{withCode(error)}</p>}
            {reply && recorded && (
              <div aria-label="Voice result">
                {reply.source === "audio" && <p className="small"><em>You said:</em> {reply.transcript}</p>}
                <p>Met: {recorded.row.met.join(", ") || "none"}</p>
                <ul className="list small">{recorded.feedback.map((l) => <li key={l}>{keepDates(l)}</li>)}</ul>
                <button type="button" onClick={next}>Next question</button>
              </div>
            )}
            {reply && !recorded && (
              <div aria-label="Voice result">
                {reply.source === "audio" && <p className="small"><em>You said:</em> {reply.transcript}</p>}
                <p>Proposed: {reply.met.join(", ") || "none"}</p>
                <p className="small muted">A keyword match, not a judge: it can miss a paraphrase or count a word you negated. Tick only what you really said. Nothing is saved until you record it.</p>
                <ul className="checks" aria-label="Criteria met">
                  {d.criteria.map((c) => (
                    <li key={c.id}><label className="field"><input type="checkbox" checked={chosen.includes(c.id)} onChange={(e) => toggle(c.id, e.target.checked)} /> {c.text}</label></li>
                  ))}
                </ul>
                <p className="chips">
                  <button type="button" disabled={saving} onClick={() => void confirm(reply)}>Record grade</button>
                  <button type="button" disabled={saving} onClick={next}>Next question</button>
                  {saving && <span className="muted small working" aria-live="polite">Recording…</span>}
                </p>
              </div>
            )}
          </div>
        )}
      </State>
    </Section>
  );
}
