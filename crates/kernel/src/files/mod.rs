//! Files on records (ADR 031): the bytes in the kernel table `files` (under RLS like every tenant table), the
//! metadata in the record's `file` field. This part reads a file's type from its contents (`sniff`); the port that
//! puts a file through its record's access follows (files-3b).
// Used by the files port (files-3b), which removes this attribute.
#[allow(dead_code)]
mod sniff;
