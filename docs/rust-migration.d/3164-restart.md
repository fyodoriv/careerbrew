# Resume a returned issue (#3164)

The Rust watcher checks the old checkout, issue and weekly allowance before one optional restart. It records each attempt before reserving a place. A crash after that record leaves the attempt unknown, with no automatic retry. The claim list explains skipped attempts and uncertain launches.
