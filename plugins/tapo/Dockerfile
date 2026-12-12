FROM python:3.15.3-slim-trixie@sha256:b70a7fb3e60ceaf202ec9643be7d05cfddd334840ec58c54cda64242d743e41d AS build
ENV PIP_NO_CACHE_DIR=1 PIP_DISABLE_PIP_VERSION_CHECK=1
COPY build-requirements.txt /src/build-requirements.txt
RUN pip install --require-hashes -r /src/build-requirements.txt
COPY sdk-python /src/sdk-python
COPY tapo /src/tapo
RUN pip wheel --no-deps --no-build-isolation -w /wheels /src/sdk-python /src/tapo

FROM python:3.15.3-slim-trixie@sha256:b70a7fb3e60ceaf202ec9643be7d05cfddd334840ec58c54cda64242d743e41d

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1 \
    PIP_DISABLE_PIP_VERSION_CHECK=1 \
    HOME=/tmp

RUN apt-get update && apt-get upgrade -y && rm -rf /var/lib/apt/lists/*
COPY tapo/requirements.txt /tmp/requirements.txt
RUN pip install --require-hashes -r /tmp/requirements.txt && rm /tmp/requirements.txt
RUN --mount=type=bind,from=build,source=/wheels,target=/wheels pip install --no-deps /wheels/*.whl && pip check

USER 1001:1001
CMD ["python", "-m", "casona_tapo"]
