import { useRef, useState } from 'react';
import { useCodexAnswer } from '../../hooks/useCodexAnswer';
import type { CodexQuestionRequest } from '../../shared/types/workspace';

function focusAnswer(field: HTMLInputElement | null) {
  field?.focus();
}

export function CodexQuestions({ id, request, onAnswered }: { id: string; request: CodexQuestionRequest; onAnswered: () => void }) {
  const answer = useCodexAnswer(id, request.token);
  const [selections, setSelections] = useState(new Map<string, number | 'custom'>());
  const [written, setWritten] = useState(new Map<string, string>());
  const [sending, setSending] = useState(false);
  const [error, setError] = useState('');
  const submitted = useRef(false);
  const answers = request.questions.map((question) => {
    const choice = selections.get(question.id);
    return [question.id, typeof choice === 'number'
      ? question.options?.[choice]?.label ?? ''
      : written.get(question.id)?.trim() ?? ''] as const;
  });
  const ready = answers.every(([, value]) => value.length > 0);

  return <form className="codex-questions" aria-label="Codex questions" onSubmit={async (event) => {
    event.preventDefault();
    if (submitted.current || !ready) return;
    const form = event.currentTarget;
    submitted.current = true;
    setSending(true);
    setError('');
    try {
      await answer(Object.fromEntries(answers));
      if (form.contains(document.activeElement) || document.activeElement === document.body) onAnswered();
    } catch (cause) {
      setError(String(cause));
      submitted.current = false;
      setSending(false);
    }
  }}>
    <div className="codex-question-list">
      {request.questions.map((question) => {
        const options = question.options ?? [];
        const choice = selections.get(question.id);
        const custom = choice === 'custom';
        return <fieldset key={question.id} disabled={sending}>
          <legend>{question.question}</legend>
          {options.map((option, index) => <button key={index} type="button"
            aria-pressed={choice === index}
            onClick={() => setSelections((previous) => new Map(previous).set(question.id, index))}>
            <span>{option.label}</span>
            {option.description && <small>{option.description}</small>}
          </button>)}
          {!!options.length && question.isOther && <button type="button" aria-pressed={custom}
            onClick={() => setSelections((previous) => new Map(previous).set(question.id, 'custom'))}>
            Write my own answer
          </button>}
          {(!options.length || custom) && <input
            type={question.isSecret ? 'password' : 'text'}
            autoComplete="off" aria-label={'Your answer to ' + question.question}
            placeholder="Your answer"
            ref={custom ? focusAnswer : undefined}
            value={written.get(question.id) ?? ''}
            onChange={(event) => {
              const value = event.currentTarget.value;
              setWritten((previous) => new Map(previous).set(question.id, value));
            }} />}
        </fieldset>;
      })}
    </div>
    <div className="codex-question-actions">
      {error && <span className="error-text" role="alert">{error}</span>}
      <button type="submit" className="primary" disabled={!ready || sending}>
        {sending ? 'Sending…' : request.questions.length === 1 ? 'Send answer' : 'Send answers'}
      </button>
    </div>
  </form>;
}
