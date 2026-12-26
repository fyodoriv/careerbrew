// Synthetic stand-in for career-ops's HTTP layer: replies come from replies.json, and each URL is logged (US-131).
import fs from 'node:fs';

const root = new URL('../', import.meta.url);
const replies = JSON.parse(fs.readFileSync(new URL('replies.json', root), 'utf8'));
// The bridge reads Job Bank Canada with Node's own fetch, so that request is answered and logged here too.
globalThis.fetch = async (url) => {
  fs.appendFileSync(new URL('requests.log', root), `${url}\n`);
  return new Response(replies[url] ?? '<feed></feed>');
};
export const makeHttpCtx = () => ({
  async fetchJson(url) {
    fs.appendFileSync(new URL('requests.log', root), `${url}\n`);
    if (!(url in replies)) throw Object.assign(new Error('not found'), { status: 404 });
    return replies[url];
  },
});
