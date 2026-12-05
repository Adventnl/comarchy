import { useEffect, useRef, useState, type FormEvent } from "react";
import "../../shared/styles/composer.css";

interface ComposerProps {
  sessionName: string;
  threadId: string | null;
  canCompose: boolean;
  visible: boolean;
  send: (text: string, threadId: string) => Promise<void>;
  onClose: () => void;
}

export function Composer({
  sessionName,
  threadId,
  canCompose,
  visible,
  send,
  onClose,
}: ComposerProps) {
  const threadAtOpen = useRef(threadId).current;
  const [text, setText] = useState("");
  const [error, setError] = useState<string>();
  const [sending, setSending] = useState(false);
  const submitting = useRef(false);
  const input = useRef<HTMLTextAreaElement>(null);
  const switched = threadId !== threadAtOpen;
  const ready = canCompose && threadId && !switched && !sending;

  useEffect(() => { if (visible) input.current?.focus(); }, [visible]);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!ready || !threadId || !text.trim() || submitting.current) return;
    submitting.current = true;
    setSending(true);
    setError(undefined);
    try {
      await send(text, threadId);
      onClose();
    } catch (failure) {
      setError(String(failure));
    } finally {
      submitting.current = false;
      setSending(false);
    }
  }

  return (
    <form
      className="terminal-composer"
      aria-label={"Instruction for " + sessionName}
      onSubmit={submit}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          onClose();
        }
        if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
          event.preventDefault();
          event.currentTarget.requestSubmit();
        }
      }}
    >
      <label className="terminal-composer-target">
        <span>To {sessionName}</span>
        <textarea
          ref={input}
          rows={3}
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          value={text}
          onChange={(event) => setText(event.target.value)}
          placeholder="Write an instruction"
        />
      </label>
      <div className="terminal-composer-actions">
        {error ? (
          <span className="terminal-composer-error" role="alert">{error}</span>
        ) : switched ? (
          <span>The conversation changed. Reopen the composer.</span>
        ) : !canCompose ? (
          <span>Continue in the terminal.</span>
        ) : null}
        <button type="button" onClick={onClose}>Close</button>
        <button type="submit" disabled={!ready || !text.trim()}>
          {sending ? "Sending…" : "Send"}
        </button>
      </div>
    </form>
  );
}
