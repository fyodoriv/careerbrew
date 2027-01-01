# One short repair for a returned issue (#3164)

The native watcher records repair decisions separately so older versions can read the restart journal.
Turn off `work_restart` to stop both launch paths.
Keep the encrypted repair journal across upgrades to preserve the one-attempt limit.
The 100,000-token instruction has no hard stop. Step 6 reads new input, cache writes and output later.
