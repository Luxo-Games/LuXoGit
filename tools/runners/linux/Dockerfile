FROM rust:1-trixie

RUN apt-get update && apt-get install -y --no-install-recommends \
    git libwayland-dev libxkbcommon-dev libxcb-render0-dev libxcb-shape0-dev \
    libxcb-xfixes0-dev libssl-dev libgl1-mesa-dri libglx-mesa0 libegl1 libegl-mesa0 \
    libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 fonts-dejavu-core \
    libicu76 libkrb5-3 zlib1g python3 pkg-config \
    && rm -rf /var/lib/apt/lists/* \
    && rustup component add clippy rustfmt \
    && useradd --create-home --shell /bin/bash runner \
    && install -d -o runner -g runner /home/runner/actions

ENV CARGO_HOME=/home/runner/.cargo
WORKDIR /home/runner/actions
ADD --chown=runner:runner runner.tar.gz ./
USER runner
RUN test -w . && git --no-lazy-fetch --version && cargo clippy --version && cargo fmt --version \
    && ./bin/Runner.Listener --version

# Accept a single-use configuration over stdin, never as a Docker argument.
ENTRYPOINT ["/bin/bash", "-ec", "read -r config; export ACTIONS_RUNNER_INPUT_JITCONFIG=$(printf %s \"$config\" | tr -d '\\r'); test -n \"$ACTIONS_RUNNER_INPUT_JITCONFIG\"; exec ./bin/Runner.Listener run"]
