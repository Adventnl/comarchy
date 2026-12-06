import { lazy, Suspense, useEffect, useState } from 'react';
import Markdown from 'react-markdown';
import type { useExplorer } from '../../hooks/useExplorer';
import { fileExtension } from '../../shared/utils/files';
import { CodeView } from './CodeView';

const PdfPreview = lazy(() => import('./PdfPreview'));
type Preview = NonNullable<ReturnType<typeof useExplorer>['preview']>;

function ImagePreview({ data, mediaType, name }: { data: ArrayBuffer; mediaType: string; name: string }) {
  const [url, setUrl] = useState('');
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const url = URL.createObjectURL(new Blob([data], { type: mediaType }));
    setUrl(url);
    setFailed(false);
    return () => URL.revokeObjectURL(url);
  }, [data, mediaType]);
  if (failed) return <div className="checkout-note" role="status">Could not display this image. Use Reveal to locate the file.</div>;
  return <div className="checkout-media">{url && <img src={url} alt={name} onError={() => setFailed(true)} />}</div>;
}

export function FilePreview({ preview }: { preview: Preview }) {
  if (preview.kind === 'error') return <div className="checkout-note" role="status">{preview.message} Use Reveal to locate the file.</div>;
  if (preview.kind === 'media') {
    if (preview.mediaType === 'application/pdf') return <Suspense fallback={<div className="checkout-note" role="status">Loading PDF…</div>}>
      <PdfPreview data={preview.data} />
    </Suspense>;
    return <ImagePreview data={preview.data} mediaType={preview.mediaType} name={preview.path} />;
  }

  const extension = fileExtension(preview.path);
  if (['md', 'markdown', 'mdx', 'docx'].includes(extension)) {
    return <div className="checkout-document" tabIndex={0}>
      {extension === 'docx'
        ? <div className="checkout-document-text">{preview.data.text || 'No document text'}</div>
        : <Markdown skipHtml components={{
          a: ({ children }) => <>{children}</>,
          img: ({ alt }) => <>{alt}</>,
        }}>{preview.data.text}</Markdown>}
      {preview.data.truncated && <div className="checkout-note">Preview limit reached</div>}
    </div>;
  }
  return <CodeView reply={preview.data} filename={preview.path} />;
}
