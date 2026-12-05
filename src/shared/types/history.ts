import type { HistoryThread } from './workspace';

export interface HistoryPage { data: HistoryThread[]; nextCursor: string | null }
