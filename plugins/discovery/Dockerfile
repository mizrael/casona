FROM python:3.13-slim

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1 \
    PIP_DISABLE_PIP_VERSION_CHECK=1

COPY discovery /src/discovery
RUN pip install /src/discovery && rm -rf /src

USER 1001:1001
CMD ["python", "-m", "casona_discovery"]
