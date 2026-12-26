for (const [id, action] of [
  ['open', 'show'],
  ['exit', 'exit'],
])
  document.getElementById(id).onclick = () => window.__TAURI__.core.invoke('studio', { action, data: {} });
