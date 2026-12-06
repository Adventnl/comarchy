import { createRoot } from 'react-dom/client';
import { WorkspacePage } from './pages/workspace';
import './shared/styles/workspace.css';
import './shared/styles/motion.css';

createRoot(document.getElementById('root')!).render(<WorkspacePage />);
