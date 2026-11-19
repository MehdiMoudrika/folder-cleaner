// The only module that touches Tauri globals. Everything else imports this.

const tauri = window.__TAURI__;

if (!tauri) {
  throw new Error("Tauri global API missing; run inside the desktop shell");
}

export const invoke = (cmd, args) => tauri.core.invoke(cmd, args);

export const listen = (event, handler) => tauri.event.listen(event, handler);

export const win = () => tauri.window.getCurrentWindow();

/// A channel for command progress: pass it as the command's channel argument.
export function channel(onMessage) {
  const channel = new tauri.core.Channel();
  channel.onmessage = onMessage;
  return channel;
}
