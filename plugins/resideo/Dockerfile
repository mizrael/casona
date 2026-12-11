FROM python:3.13-slim

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1 \
    PIP_DISABLE_PIP_VERSION_CHECK=1

COPY sdk-python /src/sdk-python
COPY resideo /src/resideo
RUN pip install /src/sdk-python /src/resideo && rm -rf /src

USER 1001:1001
CMD ["python", "-m", "casona_resideo"]
