import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { Hud } from './components/glass/Hud';
import { isHudWindow } from './ipc/desktop';
import './styles/obsidian.css';
import './styles/glass.css';

const isHud = isHudWindow();
// The HUD window is transparent, so its page must be too.
document.documentElement.classList.toggle('is-hud', isHud);

createRoot(document.getElementById('root')!).render(
  <StrictMode>{isHud ? <Hud /> : <App />}</StrictMode>,
);
