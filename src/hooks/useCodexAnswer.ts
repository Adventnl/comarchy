import { codexConnector } from '../connectors/codexConnector';

export function useCodexAnswer(id: string, token: string) {
  return (answers: Record<string, string>) => codexConnector.answer(id, token, answers);
}
