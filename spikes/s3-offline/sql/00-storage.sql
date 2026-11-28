-- PowerSync bucket storage: its own database and role on the same server (dev only; prod uses a separate server).
CREATE ROLE ps_storage LOGIN PASSWORD 'ps_storage';
CREATE DATABASE ps_storage OWNER ps_storage;
