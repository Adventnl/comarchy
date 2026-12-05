import { useMemo } from 'react';
import type { TextReply } from '../../shared/types/checkout';
import { dataExtensions, fileExtension, sourceExtensions } from '../../shared/utils/files';

const keyword = /^(as|async|await|break|case|catch|class|const|continue|def|else|enum|export|false|fn|for|from|function|if|impl|import|in|interface|let|match|mod|mut|new|nil|none|null|pub|return|self|static|struct|super|switch|this|throw|trait|true|try|type|use|var|while|yield)$/i;
const tokenPattern = /("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\/\/.*|#.*|\b\d[\d._]*\b|\b[A-Za-z_$][\w$]*\b)/g;
const lineLimit = 1800;

function HighlightedLine({ line }: { line: string }) {
  return <>{line.split(tokenPattern).map((part, index) => {
    if (index % 2 === 0) return part;
    const kind = part.startsWith('//') || part.startsWith('#') ? 'comment'
      : ['"', "'", '`'].includes(part[0] ?? '') ? 'string'
      : /^\d/.test(part) ? 'number'
      : keyword.test(part) ? 'keyword' : '';
    return kind ? <span key={index} className={'syntax-' + kind}>{part}</span> : part;
  })}</>;
}

export function CodeView({ reply, diff = false, filename }: { reply: TextReply; diff?: boolean; filename?: string }) {
  const lines = useMemo(() => reply.text.split(/\r?\n/, lineLimit + 1), [reply.text]);
  const language = fileExtension(filename ?? '');
  const highlighted = sourceExtensions.has(language) || dataExtensions.has(language);
  return <div className="checkout-code" tabIndex={0}>
    {lines.slice(0, lineLimit).map((line, index) => {
      const kind = diff ? line.startsWith('+++') || line.startsWith('---') || line.startsWith('diff ') ? ' diff-header'
        : line.startsWith('+') ? ' diff-add'
        : line.startsWith('-') ? ' diff-delete'
        : line.startsWith('@@') ? ' diff-hunk' : '' : '';
      return <div className={'checkout-line' + kind} key={index}>
        {!diff && <span className="checkout-line-number" aria-hidden="true">{index + 1}</span>}
        <code>{!diff && highlighted ? <HighlightedLine line={line} /> : line || ' '}</code>
      </div>;
    })}
    {(reply.truncated || lines.length > lineLimit) && <div className="checkout-note">Preview limit reached</div>}
  </div>;
}

