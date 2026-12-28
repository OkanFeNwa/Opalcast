// Gira dentro YouTube, Twitch e TikTok: un clic su un video lo apre in Opalcast invece che qui.
(() => {
  if (window !== top || !/(^|\.)(youtube\.com|twitch\.tv|tiktok\.com)$/.test(location.hostname) || /^(accounts|consent|id|passport)\./.test(location.hostname)) return;
  const site = location.hostname.split('.').at(-2);
  const NOT_CHANNELS = ['directory', 'videos', 'settings', 'search', 'downloads', 'turbo', 'subscriptions', 'drops', 'wallet', 'login', 'signup', 'p', 'jobs', 'store', 'inventory', 'friends', 'messages', 'prime', 'bits', 'following', 'u', 'team', 'popout', 'moderator', 'redeem', 'privacy', 'products', 'creatorcamp', 'broadcast', 'logout'];
  /** Il video a cui porta un link, oppure niente. */
  function video(href) {
    let u;
    try { u = new URL(href, location.href); } catch { return null; }
    const [a, b, c] = u.pathname.split('/').filter(Boolean), host = u.hostname.replace(/^(www|m)\./, '');
    if (host === 'youtube.com') return a === 'watch' && u.searchParams.get('v') || ['shorts', 'live'].includes(a) && b ? u.href : null;
    if (host === 'tiktok.com') return b === 'video' && c ? u.href : null;
    if (host === 'twitch.tv') return a === 'videos' && /^\d+$/.test(b ?? '') || a && !b && /^\w{3,25}$/.test(a) && !NOT_CHANNELS.includes(a.toLowerCase()) ? u.href : null;
    return null;
  }
  const ask = (what, url = '') => { location.href = `https://opalcast.invalid/${what}?u=${encodeURIComponent(url)}`; };
  const linkOf = e => { const a = e.composedPath().find(n => n instanceof HTMLAnchorElement && n.href); return a && [a, video(a.href)]; };

  /** Su TikTok il video che si sta guardando non è un link: il suo numero è nel riquadro del lettore. */
  function current() {
    if (site !== 'tiktok') return video(location.href);
    const middle = [...document.querySelectorAll('video')].map(v => [v, v.getBoundingClientRect()]).filter(([, r]) => r.height > 200)
      .sort(([, a], [, b]) => Math.abs(a.top + a.bottom - innerHeight) - Math.abs(b.top + b.bottom - innerHeight))[0]?.[0];
    const id = /\d{15,25}/.exec(middle?.closest('[id^=xgwrapper]')?.id ?? '')?.[0];
    return id ? `https://www.tiktok.com/@/video/${id}` : video(location.href);
  }

  const make = (tag, css, text = '', props = {}) => { const el = Object.assign(document.createElement(tag), { textContent: text }, props); el.style.cssText = css; return el; };
  const host = make('div', 'position:fixed;inset:0;z-index:2147483647;pointer-events:none'), root = host.attachShadow({ mode: 'closed' });
  const BTN = 'all:unset;cursor:pointer;pointer-events:auto;font:600 13px "Segoe UI",sans-serif;color:#fff;padding:7px 12px;border-radius:7px;';
  const bar = make('div', 'position:absolute;left:50%;bottom:16px;transform:translateX(-50%);display:flex;gap:2px;padding:5px;border-radius:12px;background:rgba(20,19,26,.94);border:1px solid rgba(255,255,255,.18);box-shadow:0 8px 28px rgba(0,0,0,.4);pointer-events:auto;white-space:nowrap');
  const button = (text, title, fn, on) => { const b = make('button', BTN + (on ? 'background:rgba(255,255,255,.14)' : ''), text, { title }); b.onclick = e => e.isTrusted && fn(b); bar.append(b); return b; };
  button('←', 'Indietro', () => history.back());
  for (const [id, name] of [['youtube', 'YouTube'], ['twitch', 'Twitch'], ['tiktok', 'TikTok']]) button(name, `Apri ${name}`, () => ask(id), id === site);
  const watch = button('Guarda in Opalcast', 'Apre il video di questa pagina', () => { const url = current(); if (url) ask('play', url); });
  watch.style.background = '#CFC4FF'; watch.style.color = '#1b1726';
  const add = make('button', `${BTN}position:absolute;display:none;background:rgba(20,19,26,.94);border:1px solid rgba(255,255,255,.3)`, '', { title: 'Aggiungi alla coda di Opalcast' });
  root.append(bar, add);

  /** Il video sotto il puntatore e il suo riquadro: sopra ci parte l'anteprima, che non è un link. */
  let over = null, area = null;
  const hide = () => { add.style.display = 'none'; over = null; };
  const inside = e => over && e.clientX >= area.left && e.clientX <= area.right && e.clientY >= area.top && e.clientY <= area.bottom;
  add.onclick = e => { if (!e.isTrusted || !over) return; ask('queue', over); add.textContent = '✓ In coda'; };
  addEventListener('mouseover', e => {
    if (site !== 'youtube' || e.composedPath().includes(host)) return;
    const [a, url] = linkOf(e) ?? [], box = a?.getBoundingClientRect();
    if (inside(e)) return;
    if (!url || box.height < 80) return hide();
    over = url; area = box;
    add.textContent = '+ In coda';
    add.style.cssText += `;display:block;left:${Math.max(box.left + 8, 8)}px;top:${Math.max(box.top + 8, 64)}px`;
  }, true);
  addEventListener('scroll', hide, true);

  addEventListener('click', e => {
    if (!e.isTrusted || e.button || e.composedPath().includes(host)) return;
    const [link, found] = linkOf(e) ?? [], url = found ?? (!link && inside(e) && !e.target.closest('button') ? over : null);
    if (!url) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    ask(e.ctrlKey && site === 'youtube' ? 'queue' : 'play', url);
  }, true);
  const mount = () => {
    if (!host.isConnected) document.documentElement?.append(host);
    watch.style.display = current() ? '' : 'none';
  };
  setInterval(mount, 700);
})();
