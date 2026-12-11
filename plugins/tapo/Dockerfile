FROM python:3.13-slim

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1 \
    PIP_DISABLE_PIP_VERSION_CHECK=1 \
    HOME=/tmp

COPY sdk-python /src/sdk-python
COPY tapo /src/tapo
RUN pip install /src/sdk-python /src/tapo && rm -rf /src

USER 1001:1001
CMD ["python", "-m", "casona_tapo"]
