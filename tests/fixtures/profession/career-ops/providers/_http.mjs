// Synthetic stand-in for career-ops's HTTP layer: replies come from replies.json, and each URL is logged (US-131).
import fs from 'node:fs';

const root = new URL('../', import.meta.url);
const replies = JSON.parse(fs.readFileSync(new URL('replies.json', root), 'utf8'));
export const makeHttpCtx = () => ({
  async fetchJson(url) {
    fs.appendFileSync(new URL('requests.log', root), `${url}\n`);
    if (!(url in replies)) throw Object.assign(new Error('not found'), { status: 404 });
    return replies[url];
  },
});
