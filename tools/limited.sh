#!/bin/bash
# Runs the speed test in a small Linux machine that is slowed down, has 2 cores, 4 GB of memory,
# no graphics card and no network. Needs Docker.
# Usage: tools/limited.sh build
#        tools/limited.sh data   (copies the test data in; run after "prepare")
#        tools/limited.sh run <drawing method> [processor time, default 1700 of 5000] [test, default all]
set -euo pipefail
cd "$(dirname "$0")/.."
image=mf-limited
common=(--rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD:/work" -w /work)
case ${1:-} in
  build)
    docker build -t $image - < Dockerfile.limited
    docker run "${common[@]}" -v "$HOME/.cargo/registry:/opt/cargo/registry" $image \
      cargo build --release -p mf-speedtest --target-dir target/linux
    ;;
  data)
    # The test data lives on the test machine's own disk: reading through the shared folder
    # costs far more processor time than a real disk, and would make every result worse.
    docker volume create mf-data >/dev/null
    docker run --rm --user "$(id -u):$(id -g)" -v "$PWD/data:/from:ro" -v mf-data:/to $image \
      sh -c 'rm -rf /to/* && cp -a /from/. /to/ && ls /to | wc -l'
    ;;
  run)
    quota=${3:-1700}
    # The short period matters: the usual 100 ms would itself cause freezes.
    docker run "${common[@]}" --network none --cpuset-cpus 0,1 --memory 4g --memory-swap 4g \
      --cpu-period 5000 --cpu-quota "$quota" \
      -e SLINT_BACKEND="winit-$2" -e LIBGL_ALWAYS_SOFTWARE=1 -e MF_LABEL="limited-$2-$quota" -e MF_PART=data/part-single.txt -e MF_EXPERIMENT -v mf-data:/work/data \
      $image sh -c 'Xvfb :99 -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
        while [ ! -e /tmp/.X11-unix/X99 ]; do sleep 0.2; done
        DISPLAY=:99 exec target/linux/release/mf-speedtest "$0"' "${4:-all}"
    ;;
  *) sed -n '2,6p' "$0"; exit 2 ;;
esac
