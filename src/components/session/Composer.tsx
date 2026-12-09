import { useContext, useEffect, useRef, useState, type FormEvent } from "react";
import { PresenceOpen } from "../motion/Presence";
import "../../shared/styles/composer.css";

interface ComposerProps {
  sessionName: string;
  threadId: string | null;
  canCompose: boolean;
  visible: boolean;
  copyOnly: boolean;
  copy: (text: string) => Promise<void>;
  send: (text: string, threadId: string) => Promise<void>;
  onClose: () => void;
}

export function Composer({
  sessionName,
  threadId,
  canCompose,
  visible,
  copyOnly,
  copy,
  send,
  onClose,
}: ComposerProps) {
  const open = useContext(PresenceOpen);
  const threadAtOpen = useRef(threadId).current;
  const [text, setText] = useState("");
  const [error, setError] = useState<string>();
  const [copied, setCopied] = useState(false);
  const [sending, setSending] = useState(false);
  const submitting = useRef(false);
  const input = useRef<HTMLTextAreaElement>(null);
  const switched = threadId !== threadAtOpen;
  const ready = !switched && !sending && (copyOnly || (canCompose && threadId));

  useEffect(() => { if (visible && open) input.current?.focus(); }, [visible, open]);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!ready || !text.trim() || submitting.current) return;
    submitting.current = true;
    setSending(true);
    setError(undefined);
    try {
      if (copyOnly) {
        await copy(text);
        if (input.current?.value === text) setCopied(true);
      } else if (threadId) {
        await send(text, threadId);
        onClose();
      }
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
          onChange={(event) => { setCopied(false); setText(event.target.value); }}
          placeholder="Write an instruction"
        />
      </label>
      {error && <div className="terminal-composer-error" role="alert">{error}</div>}
      <div className="terminal-composer-actions">
        <span role="status">
          {switched ? "The conversation changed. Reopen the composer."
            : copied ? "Copied. Paste into the terminal."
            : !canCompose && !copyOnly ? "Continue in the terminal." : ""}
        </span>
        <button type="button" onClick={onClose}>Close</button>
        <button type="submit" disabled={!ready || !text.trim()}>
          {copyOnly ? "Copy prompt" : sending ? "Sending…" : "Send"}
        </button>
      </div>
    </form>
  );
}
