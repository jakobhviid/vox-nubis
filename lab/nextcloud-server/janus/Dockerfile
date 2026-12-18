# Janus for the lab's High Performance Backend: Debian's package (forky, the first suite with Janus 1.4), configured by
# the files seed-container.sh calls writes to /opt/nc/calls/janus, mounted on /etc/janus.
FROM debian:forky-slim
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends janus \
 && rm -rf /var/lib/apt/lists/*
ENTRYPOINT ["janus", "--configs-folder=/etc/janus"]
