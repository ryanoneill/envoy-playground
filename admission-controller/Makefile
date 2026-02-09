.PHONY: build test check clippy docker-build clean

IMAGE_NAME ?= admission-controller
IMAGE_TAG ?= latest

build:
	cargo build --release --lib

test:
	cargo test

check:
	cargo check

clippy:
	cargo clippy -- -D warnings

docker-build:
	docker build -t $(IMAGE_NAME):$(IMAGE_TAG) .

clean:
	cargo clean
