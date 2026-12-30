# Contract vnext

Frozen by the merge queue from v341 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

`Write` takes a variant `File { at, name, bytes }`: a file on a record's `file` field, written in the batch's unit
of work with every check of `Files::put_file` (ADR 031 decision 9). It answers the file's metadata (`name`, `type`,
`size`, `sha256`).

## Who must follow

A module that matches `Write` exhaustively adds the arm (mod-occurrences does here). Nothing else changes: a module
that writes no file in a batch is unaffected, and `Files::put_file` behaves as before.
