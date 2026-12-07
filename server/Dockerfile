# WattForge server: workout editor + API. Build from the repo root:
#   docker build -f server/Dockerfile -t wattforge-server .
FROM python:3.13-alpine
WORKDIR /app
COPY server/wfserver.py /app/server/wfserver.py
COPY editor/*.html editor/*.css editor/*.js /app/editor/
COPY design/fonts/*.ttf /app/editor/fonts/
ENV WF_DATA=/data WF_EDITOR=/app/editor WF_PORT=8080 PYTHONUNBUFFERED=1
VOLUME /data
EXPOSE 8080
USER 1000:1000
CMD ["python3", "/app/server/wfserver.py"]
