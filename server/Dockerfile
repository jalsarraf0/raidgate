# Build from the raidgate repo root: docker build -f server/Dockerfile .
FROM python:3.12-slim

WORKDIR /app
ENV PYTHONPATH=/app

COPY rating /app/rating
COPY server /app/server
COPY web /app/web

RUN pip install --no-cache-dir -r /app/server/requirements.txt

EXPOSE 8791
CMD ["uvicorn", "server.app:app", "--host", "0.0.0.0", "--port", "8791"]
