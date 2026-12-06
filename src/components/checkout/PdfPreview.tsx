import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { getDocument, GlobalWorkerOptions, type PDFDocumentProxy, type RenderTask } from 'pdfjs-dist/legacy/build/pdf.mjs';
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';

GlobalWorkerOptions.workerSrc = workerUrl;

const loadError = 'Could not preview this PDF. Use Reveal to locate the file.';

function PdfPage({ document, number, direction }: { document: PDFDocumentProxy; number: number; direction: 'forward' | 'backward' }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [status, setStatus] = useState<'loading' | 'ready' | 'failed'>('loading');

  useEffect(() => {
    const target = canvas.current!;
    let cancelled = false;
    let render: RenderTask | undefined;
    setStatus('loading');
    void document.getPage(number).then((page) => {
      if (cancelled) return;
      const size = page.getViewport({ scale: 1 });
      const scale = Math.min(2, 1800 / Math.max(size.width, size.height));
      const viewport = page.getViewport({ scale });
      target.width = Math.ceil(viewport.width);
      target.height = Math.ceil(viewport.height);
      render = page.render({ canvas: target, viewport });
      return render.promise.then(() => {
        if (!cancelled) setStatus('ready');
      });
    }).catch(() => { if (!cancelled) setStatus('failed'); });
    return () => {
      cancelled = true;
      render?.cancel();
    };
  }, [document, number]);

  return <div className="checkout-media" tabIndex={0}>
    {status !== 'ready' && <div className="checkout-note" role="status">
      {status === 'failed' ? 'Could not display this page.' : 'Loading page…'}
    </div>}
    <canvas ref={canvas} hidden={status !== 'ready'} data-page-direction={direction} aria-label={`Page ${number}`} role="img" />
  </div>;
}

export default function PdfPreview({ data }: { data: ArrayBuffer }) {
  const [document, setDocument] = useState<PDFDocumentProxy>();
  const [error, setError] = useState('');
  const [{ page, direction }, setPage] = useState<{ page: number; direction: 'forward' | 'backward' }>({ page: 1, direction: 'forward' });
  useEffect(() => {
    let current = true;
    setDocument(undefined);
    setError('');
    const task = getDocument({
      data: new Uint8Array(data.slice(0)),
      enableXfa: false,
      useWasm: false,
      maxImageSize: 16_000_000,
      canvasMaxAreaInBytes: 64_000_000,
    });
    void task.promise.then((pdf) => {
      if (current) {
        setPage((current) => ({ ...current, page: Math.min(current.page, pdf.numPages) }));
        setDocument(pdf);
      }
    }).catch((reason) => {
      if (current) setError(reason?.name === 'PasswordException'
        ? 'This PDF is password protected. Use Reveal to locate the file.'
        : loadError);
    });
    return () => {
      current = false;
      void task.destroy().catch(() => {});
    };
  }, [data]);

  if (!document) return <div className="checkout-note" role="status">{error || 'Loading PDF…'}</div>;
  return <>
    <div className="checkout-pdf-toolbar">
      <button type="button" className="icon-button" aria-label="Previous page" title="Previous page" disabled={page <= 1}
        onClick={() => setPage({ page: page - 1, direction: 'backward' })}><ChevronLeft /></button>
      <span role="status">Page {page} of {document.numPages}</span>
      <button type="button" className="icon-button" aria-label="Next page" title="Next page" disabled={page >= document.numPages}
        onClick={() => setPage({ page: page + 1, direction: 'forward' })}><ChevronRight /></button>
    </div>
    <PdfPage key={page} document={document} number={page} direction={direction} />
  </>;
}
