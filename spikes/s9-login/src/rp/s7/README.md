Verbatim copies of `spikes/s7-identity/tx/src/{identity,session,problems}.ts` (the S7 token exchange's upstream token
verification, session issuing and reason codes). The S9 app imports them so the login ends in exactly the checks S7
accepts. Test `S7 parity` fails if a copy drifts from the S7 file.
