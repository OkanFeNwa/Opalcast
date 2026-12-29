const seconds = t => { const m = /^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s?)?$/.exec(t ?? ''); return m ? (+m[1] || 0) * 3600 + (+m[2] || 0) * 60 + (+m[3] || 0) : 0; };

/** Riconosce un video di YouTube, Twitch o TikTok dal link. Solo codici con la forma attesa: il link può venire da altri. */
export function videoLink(text) {
  let u;
  try { u = new URL(text.trim()); } catch { return null; }
  if (!/^https?:$/.test(u.protocol)) return null;
  const host = u.hostname.toLowerCase().replace(/^(www|m|music)\./, ''), path = u.pathname.split('/').filter(Boolean);
  const start = seconds(u.searchParams.get('t') ?? u.searchParams.get('start'));
  const at = start ? `t=${start}` : '';
  if (host === 'youtube.com' || host === 'youtube-nocookie.com' || host === 'youtu.be') {
    const id = host === 'youtu.be' ? path[0] : ['shorts', 'live', 'embed', 'v'].includes(path[0]) ? path[1] : path[0] === 'watch' ? u.searchParams.get('v') : null;
    return /^[\w-]{11}$/.test(id ?? '') ? { site: 'youtube', id, start, url: `https://www.youtube.com/watch?v=${id}${at && '&' + at}` } : null;
  }
  if (host === 'twitch.tv') {
    if (path[0] === 'videos' && /^\d{5,15}$/.test(path[1] ?? '')) return { site: 'twitch', video: true, id: path[1], start, url: `https://www.twitch.tv/videos/${path[1]}${at && '?' + at}` };
    return path.length === 1 && /^\w{3,25}$/.test(path[0]) && !['videos', 'directory', 'settings', 'search', 'downloads'].includes(path[0]) ? { site: 'twitch', id: path[0], start: 0, url: `https://www.twitch.tv/${path[0]}` } : null;
  }
  if (host === 'tiktok.com') {
    const id = path[1] === 'video' ? path[2] : path[0] === 'player' ? path[2] : null;
    return /^\d{10,25}$/.test(id ?? '') ? { site: 'tiktok', id, start: 0, url: `https://www.tiktok.com/${path[0] === 'player' ? '@' : path[0]}/video/${id}` } : null;
  }
  return null;
}

/** File del computer di qualcuno: un indirizzo finto, che solo Opalcast capisce. */
export const isFile = url => /^https:\/\/file\.opalcast\.invalid\/[0-9a-f]{32}$/.test(url);

/** I link brevi di TikTok vanno prima aperti per sapere quale video sono. */
export const isShort = text => /^https?:\/\/((vm|vt)\.tiktok\.com\/|(www\.)?tiktok\.com\/t\/)[\w-]+\/?(\?|$)/i.test(text.trim());
