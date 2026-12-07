import { Annotation, Compartment, EditorState, Transaction } from '@codemirror/state';
import { EditorView, keymap } from '@codemirror/view';
import { languages } from '@codemirror/language-data';
import { basicSetup } from 'codemirror';
import { useEffect, useLayoutEffect, useRef } from 'react';

const theme = EditorView.theme({
  '&': { height: '100%', color: 'var(--text)', backgroundColor: 'var(--panel)' },
  '.cm-scroller': { fontFamily: 'var(--mono)', fontSize: '12px', lineHeight: '1.55' },
  '.cm-content': { caretColor: 'var(--text)' },
  '.cm-gutters': { backgroundColor: 'var(--panel)', color: 'var(--muted)', borderColor: 'var(--line)' },
  '&.cm-focused': { outline: 'none' },
}, { dark: true });

const fromDisk = Annotation.define<boolean>();

function editorText(text: string) {
  return text.replace(/\r\n?/g, '\n');
}

export default function TextEditor({ path, text, original, onChange, onSave }: {
  path: string;
  text: string;
  original: string;
  onChange: (text: string) => void;
  onSave: () => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<EditorView>(null);
  const latest = useRef({ text, original, onChange, onSave });
  useLayoutEffect(() => { latest.current = { text, original, onChange, onSave }; });

  useEffect(() => {
    if (!host.current) return;
    const language = new Compartment();
    const view = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: editorText(latest.current.text),
        extensions: [
          theme, basicSetup, language.of([]),
          EditorView.contentAttributes.of({ 'aria-label': path, spellcheck: 'false' }),
          keymap.of([{ key: 'Mod-s', preventDefault: true, run: () => {
            latest.current.onSave();
            return true;
          } }]),
          EditorView.updateListener.of((update) => {
            if (!update.docChanged || update.transactions.some((transaction) => transaction.annotation(fromDisk))) return;
            const original = latest.current.original;
            const text = update.state.doc.toString();
            const crlf = original.includes('\r\n') && !/(^|[^\r])\n|\r(?!\n)/.test(original);
            latest.current.onChange(text === editorText(original) ? original : crlf ? text.replaceAll('\n', '\r\n') : text);
          }),
        ],
      }),
    });
    editor.current = view;
    let active = true;
    const filename = path.split('/').at(-1)?.toLowerCase();
    const syntax = languages.find((language) =>
      language.extensions?.some((extension) => filename?.endsWith('.' + extension)) ||
      (filename && language.filename?.test(filename)),
    );
    void syntax?.load().then((support) => {
      if (active) view.dispatch({ effects: language.reconfigure(support) });
    }).catch(() => undefined);
    return () => {
      active = false;
      editor.current = null;
      view.destroy();
    };
  }, [path]);

  useEffect(() => {
    const view = editor.current;
    const incoming = editorText(text);
    if (view && view.state.doc.toString() !== incoming) {
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: incoming },
        annotations: [fromDisk.of(true), Transaction.addToHistory.of(false)],
      });
    }
  }, [text]);

  return <div className="checkout-editor" ref={host} />;
}
