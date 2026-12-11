FROM python:3.13-slim

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1 \
    PIP_DISABLE_PIP_VERSION_CHECK=1

COPY mysa/requirements.txt /src/requirements.txt
RUN pip install --require-hashes -r /src/requirements.txt
COPY sdk-python /src/sdk-python
COPY mysa /src/mysa
RUN pip install --no-deps /src/sdk-python /src/mysa && rm -rf /src

USER 1001:1001
CMD ["python", "-m", "casona_mysa"]
