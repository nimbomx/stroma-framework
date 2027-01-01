#!/bin/sh
# Corre una vez, al crear la base. El programa entra con este usuario: lee y escribe filas, pero no crea ni borra tablas, no es dueño de
# nada y no se salta las reglas por fila. Las tablas que creen las migraciones llegan con sus permisos.
set -e
psql -v ON_ERROR_STOP=1 -v clave="$CLAVE_BD_WEB" -U postgres -d __NOMBRE__ <<'SQL'
CREATE ROLE __NOMBRE___web LOGIN PASSWORD :'clave';
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO __NOMBRE___web;
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO __NOMBRE___web;
SQL
