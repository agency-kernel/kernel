FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends pgbouncer && rm -rf /var/lib/apt/lists/*
COPY pgbouncer.ini userlist.txt /etc/pgbouncer/
USER postgres
CMD ["pgbouncer", "/etc/pgbouncer/pgbouncer.ini"]
