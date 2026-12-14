import { useState } from 'react';

export interface GitOutput {
  label: string;
  startedAt: number;
  lastOutputAt: number;
  lines: string[];
  result?: { success: boolean; message?: string };
}

export function useGitOutput() {
  const [output, setOutput] = useState<GitOutput>();

  function startOutput(label: string) {
    const startedAt = performance.now();
    setOutput({ label, startedAt, lastOutputAt: startedAt, lines: [] });
    return {
      write(line: string) {
        const lastOutputAt = performance.now();
        setOutput((current) => current?.startedAt === startedAt
          ? { ...current, lastOutputAt, lines: [...current.lines.slice(-199), line.slice(0, 4096)] }
          : current);
      },
      finish(success: boolean, message?: string) {
        setOutput((current) => current?.startedAt === startedAt
          ? { ...current, result: { success, message } }
          : current);
      },
    };
  }

  return { output, startOutput, dismissOutput: () => setOutput(undefined) };
}
