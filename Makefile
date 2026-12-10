SHELL := /bin/bash
.DEFAULT_GOAL := help

PNPM ?= pnpm
CARGO ?= cargo
OUTPUT_DIR ?= target/release-local
VERSION ?= $(shell node -p "require('./apps/desktop/src-tauri/tauri.conf.json').version")
BUILD_TARGET ?= ./scripts/build-target.sh
ANDROID_BUILD ?= ./scripts/build-android.sh

# 官网三端：Cloudflare Pages（海外）、EdgeOne Pages（大陆镜像）、
# virgo.apikv.com（k1 集群，经 Pangolin 转 10.10.31.240:443）。
CF_PROJECT ?= virgo-overseas
EO_PROJECT ?= virgo-site
K8S_IMAGE ?= ccr.ccs.tencentyun.com/sumery/virgo-site
K8S_TAG ?= $(shell git rev-parse --short HEAD)
CHART_DIR ?= web/deploy/chart/virgo
SPONSOR_IMAGE ?= ccr.ccs.tencentyun.com/sumery/virgo-sponsor-api
SPONSOR_TAG ?= $(shell git rev-parse --short HEAD)
SPONSOR_CHART_DIR ?= apps/sponsor-api/deploy/chart/sponsor-api
SYNC_IMAGE ?= ccr.ccs.tencentyun.com/sumery/todo-sync-api
SYNC_TAG ?= $(shell git rev-parse --short HEAD)
SYNC_CHART_DIR ?= apps/sync-server/deploy/chart/todo-sync
SYNC_NAMESPACE ?= todo
# virgo-auth 所在命名空间：sync-secret 从它的 Pod 派生令牌公钥。
AUTH_NAMESPACE ?= virgo

# Trae 部署平台（预览/分享用）：CLI 由 Trae 的 deployment 插件提供，
# 只在 Trae 会话的终端里带凭据与会话上下文，会话外的 shell 会被预检拦下。
TRAE_CLI ?= $(lastword $(sort $(wildcard $(HOME)/.trae-cn/plugins/trae-remote-official/deployment/*/skills/deployment/scripts/trae-deploy)))
TRAE_SITE_NAME ?= Virgo 官网
TRAE_SITE_ID ?=
TRAE_ACCESS ?= public
TRAE_APP_TAGS ?= 123,289

.PHONY: help install dev icon check check-quick hooks build bundle-macos package-macos package-macos-signed \
        comm-build build-mac-arm64 build-win-x64 build-linux-x64 build-android \
        site-build pages-deploy pages-deploy-eo site-image k8s-deploy argo-apply site-deploy trae-deploy \
        site-release site-release-check site-release-gate site-release-build site-release-push \
        site-release-write site-release-mirror site-release-pages \
        sponsor-image sponsor-k8s-deploy sponsor-argo-apply \
        sync-secret sync-image sync-k8s-deploy sync-argo-apply

help: ## List available build and packaging targets
	@printf '%s\n' \
	  'make install               Install locked frontend dependencies' \
	  'make dev                   Start the Tauri desktop app' \
	  'make icon                  Regenerate desktop and PWA icons' \
	  'make check                 Run the complete repository verification gate (manual, slow)' \
	  'make check-quick           Run the pre-push gate (target < 2 min)' \
	  'make hooks                 Install the tracked pre-push hook' \
	  'make build                 Build release CLI and production web assets' \
	  'make bundle-macos          Build Todo.app without creating archives' \
	  'make package-macos         Build local unsigned archives and checksums' \
	  'make package-macos-signed  Sign, notarize, and package release artifacts' \
	  'make comm-build            按宿主构建唯一保留的目标（mac arm64 / win x64 / linux x64）' \
	  'make build-android         Android arm64-v8a（强制 aarch64，需 Android SDK/NDK）' \
	  '' \
	  '官网（三端）：' \
	  'make site-release          【发布入口】本机全流程：TCR 镜像 + 两站 + GitLab' \
	  'make site-release-check    发布前置门禁（凭据/干净工作区/GitLab remote）' \
	  'make site-release-push     只推镜像到 TCR（跨境推送失败时单独重跑）' \
	  'make site-release-write    只回写 values-prod.yaml 并提交' \
	  'make site-release-mirror   只推送 GitHub 并镜像到 GitLab' \
	  'make site-release-pages    只发 Cloudflare/EdgeOne（不动集群）' \
	  'make site-deploy           旧入口：三端全发（含 helm，bootstrap/回滚用）' \
	  'make pages-deploy         Cloudflare Pages（virgo-overseas）' \
	  'make pages-deploy-eo      EdgeOne Pages（virgo-site，官方下载链接指向的边缘）' \
	  'make k8s-deploy           virgo.apikv.com（k1 集群，立即 helm 部署）' \
	  'make argo-apply           注册 ArgoCD Application（GitOps）' \
	  'make trae-deploy          发布到 Trae 部署平台（含权限预检，需在 Trae 会话终端运行）' \
	  '' \
	  '发布产物（决策⑦）：' \
	  'make release-stage        构建产物 staged 进 web/public/dl/releases/$(VERSION)' \
	  'make bucket-push          冷备：产物推对象存储桶（复用 Scorpius cosput/.env）' \
	  '' \
	  '链接库同步服务：' \
	  'make sync-secret          创建 todo 命名空间与随机 token Secret' \
	  'make sync-k8s-deploy      构建镜像并立即 helm 部署' \
	  'make sync-argo-apply      注册 todo-sync 的 ArgoCD Application' \
	  '' \
	  'Override the local package output directory with:' \
	  '  make package-macos OUTPUT_DIR=target/my-release'

install: ## Install dependencies exactly as recorded in pnpm-lock.yaml
	$(PNPM) install --frozen-lockfile

# Development ---------------------------------------------------------------

dev: ## Start Vite and the native Tauri shell
	$(PNPM) --filter @todo/desktop tauri dev

icon: ## Regenerate all native and PWA icon sizes
	$(PNPM) --filter @todo/desktop icon

check: ## Run format, tests, clippy, builds, e2e, and diff checks (manual, slow)
	./scripts/verify.sh

check-quick: ## Run the pre-push gate (Rust + web, target under 2 minutes)
	./scripts/verify-quick.sh

hooks: ## Install the tracked pre-push hook
	git config core.hooksPath .githooks
	@echo 'pre-push hook installed: .githooks/pre-push'

# Build and package ----------------------------------------------------------

build: ## Build the release CLI and production web assets
	$(CARGO) build --locked --release -p todo-cli
	$(PNPM) --filter @todo/desktop build

bundle-macos: ## Build "target/release/bundle/macos/Sumery Virgo.app"
	@[ "$$(uname -m)" = "arm64" ] || { echo "bundle-macos: 构建矩阵只保留 macOS arm64，请在 Apple Silicon 上构建" >&2; exit 1; }
	env \
	  -u APPLE_SIGNING_IDENTITY \
	  -u APPLE_ID \
	  -u APPLE_PASSWORD \
	  -u APPLE_TEAM_ID \
	  -u APPLE_API_ISSUER \
	  -u APPLE_API_KEY \
	  -u APPLE_API_KEY_PATH \
	  $(PNPM) --filter @todo/desktop tauri build --bundles app

package-macos: ## Build ad-hoc signed local archives; do not distribute them
	OUTPUT_DIR="$(abspath $(OUTPUT_DIR))" SIGN_AND_NOTARIZE=0 ./scripts/package-macos.sh

package-macos-signed: ## Build Developer ID signed and notarized release archives
	OUTPUT_DIR="$(abspath $(OUTPUT_DIR))" SIGN_AND_NOTARIZE=1 ./scripts/package-macos.sh

# 桌面端多平台构建。Tauri 安装包只能在对应宿主上生成：
# mac-* 在 macOS，win-* 在 Windows，linux-* 在 Linux。
# 在错误宿主上会明确报错，不假装成功。
# 构建矩阵（见 AGENTS.md）：只保留 macOS arm64、Windows x64、Linux x64（deb/rpm）。
# Intel/universal macOS、Windows arm64、Linux AppImage 已不再构建。
comm-build: ## 按宿主构建保留目标（mac arm64 / win x64 / linux x64）
	@case "$$(uname -s)" in \
	  Darwin) $(MAKE) --no-print-directory build-mac-arm64 ;; \
	  Linux) $(MAKE) --no-print-directory build-linux-x64 ;; \
	  MINGW*|MSYS*|CYGWIN*|Windows_NT) $(MAKE) --no-print-directory build-win-x64 ;; \
	  *) echo "comm-build: 无法识别宿主" >&2; exit 1 ;; \
	esac
build-mac-arm64: ## macOS Apple Silicon
	$(BUILD_TARGET) mac-arm64
build-win-x64: ## Windows x64
	$(BUILD_TARGET) win-x64
build-linux-x64: ## Linux x64 (deb, rpm)
	$(BUILD_TARGET) linux-x64
build-android: ## Android arm64-v8a（构建 + 自动签名，产物落 dist/）
	$(ANDROID_BUILD)

# Landing site ---------------------------------------------------------------

site-build:
	cd web && pnpm run build

# 海外站。需要本机已登录 Wrangler（`pnpm dlx wrangler@4.152.0 login`）。
pages-deploy: site-build ## Publish the landing site to Cloudflare Pages
	cd web && pnpm dlx wrangler@4.152.0 pages deploy dist --project-name=$(CF_PROJECT) --branch=main

# 大陆镜像。需要本机已登录 EdgeOne CLI（`edgeone login --site china`）。
pages-deploy-eo: site-build ## Publish the landing site to EdgeOne Pages
	cd web && pnpm dlx edgeone@1.6.46 makers deploy dist -n $(EO_PROJECT) -e production

# --- 本机发布（取代 CI 自动部署）-------------------------------------------
#
# 为什么搬到本机：镜像 73.5 MB，GitHub runner 在境外、TCR 在境内，跨境推送实测
# 9.0s / 424.9s / >30min 超时，历史失败率约 36%。本机到 TCR 建连 0.13s。
#
# 发布 = 四步，每步都可单独重跑：
#   make site-release-check   前置门禁（凭据 / 干净工作区 / 门禁绿 / amd64 buildx）
#   make site-release-build   构建静态站并校验产物
#   make site-release-push    推镜像到 TCR，打印 digest
#   make site-release-write   回写 values-prod.yaml 并提交
#   make site-release-mirror  把 main 镜像到 GitLab（ArgoCD 的唯一源）
#   make site-release         以上全跑
#
# 之所以拆开：跨境推送可能耗时数分钟，中途失败时应当只重跑那一步，而不是重来。

SITE_DOCKERFILE ?= web/deploy/k8s/Dockerfile
GITLAB_REMOTE  ?= gitlab
GITLAB_REPO    ?= sumery/virgo

# 发布门禁：宁可在这里拦住，也不要在推送十分钟后才发现凭据缺失。
site-release-check: ## Preflight for a local release (credentials, clean tree, gate)
	@set -e; \
	echo "== 发布前置检查 =="; \
	command -v docker >/dev/null || { echo "✗ 缺 docker"; exit 1; }; \
	docker buildx version >/dev/null 2>&1 || { echo "✗ 缺 docker buildx"; exit 1; }; \
	docker buildx inspect --bootstrap >/dev/null 2>&1 || { echo "✗ buildx builder 不可用"; exit 1; }; \
	docker run --rm --platform linux/amd64 alpine:3 true >/dev/null 2>&1 \
	  || { echo "✗ 无法运行 linux/amd64 容器：先在 Docker Desktop 打开 Rosetta/多架构支持"; exit 1; }; \
	echo "· docker + buildx + amd64 模拟均可用"; \
	if ! grep -q "ccr.ccs.tencentyun.com" ~/.docker/config.json 2>/dev/null; then \
	  echo "✗ 未登录 TCR：先 docker login ccr.ccs.tencentyun.com（凭据问维护者）"; exit 1; \
	fi; \
	echo "· 已登录 TCR"; \
	if [ -n "$$(git status --porcelain)" ]; then \
	  echo "✗ 工作区不干净：发布要回写 values-prod.yaml 并提交，请先提交或 stash"; \
	  git status --short | head -10; exit 1; \
	fi; \
	echo "· 工作区干净"; \
	git remote get-url $(GITLAB_REMOTE) >/dev/null 2>&1 \
	  || { echo "✗ 缺 $(GITLAB_REMOTE) remote —— ArgoCD 看不到发布"; exit 1; }; \
	echo "· GitLab remote 就绪"; \
	echo "· 版本 tag: $(K8S_TAG)"

# 发布前跑仓库门禁。单独成目标而不是并进 check：`make check` 要跑 Playwright，
# 发布时未必需要，但 fmt/clippy/test 必须绿——发布的是要上生产的东西。
site-release-gate: ## Run the repository gate before releasing
	@echo "== 发布门禁（fmt + clippy + test + contract）=="
	@./scripts/verify-quick.sh rust
	@echo "· 门禁绿"

site-release-build: ## Build the static site and verify dist exists
	@set -e; \
	echo "== 构建静态站 =="; \
	cd web && $(PNPM) run build; \
	cd ..; \
	test -f web/dist/index.html || { echo "✗ web/dist/index.html 不存在，构建产物异常"; exit 1; }; \
	printf "· dist 大小: "; du -sh web/dist | cut -f1

site-release-push: ## Build and push the site image to TCR, print the digest
	@set -e; \
	echo "== 推送镜像 $(K8S_IMAGE):$(K8S_TAG) =="; \
	start=$$(date +%s); \
	docker buildx build --platform linux/amd64 -f $(SITE_DOCKERFILE) \
	  -t $(K8S_IMAGE):$(K8S_TAG) --push web; \
	digest=$$(docker buildx imagetools inspect $(K8S_IMAGE):$(K8S_TAG) --format '{{.Manifest.Digest}}'); \
	test -n "$$digest" || { echo "✗ 拿不到 digest，推送可能未生效"; exit 1; }; \
	echo "· digest: $$digest"; \
	echo "· 耗时: $$(( $$(date +%s) - start ))s"; \
	printf '%s\n' "$$digest" > target/site-image.digest; \
	echo "· 已写 target/site-image.digest（回写用）"

# 回写用 "<sha>@sha256:<digest>"：ArgoCD 靠 digest 识别同一 sha 的重新推送。
site-release-write: ## Write the image tag into values-prod.yaml and commit
	@set -e; \
	test -f target/site-image.digest || { echo "✗ 缺 target/site-image.digest —— 先 make site-release-push"; exit 1; }; \
	digest=$$(cat target/site-image.digest); \
	tag="$(K8S_TAG)@$$digest"; \
	echo "== 回写 values-prod.yaml =="; \
	python3 - "$$tag" <<-'PY'; \
	import re, sys
	from pathlib import Path
	path = Path("web/deploy/chart/virgo/values-prod.yaml")
	text = path.read_text()
	updated, count = re.subn(r'(?m)^    tag: ".*"$$', f'    tag: "{sys.argv[1]}"', text, count=1)
	if count != 1:
	    raise SystemExit("values-prod.yaml 里没有找到唯一的 image.tag 行")
	path.write_text(updated)
	print(f"· tag = {sys.argv[1]}")
	PY
	if git diff --quiet -- web/deploy/chart/virgo/values-prod.yaml; then \
	  echo "· tag 未变化，跳过提交"; \
	else \
	  git add web/deploy/chart/virgo/values-prod.yaml; \
	  git commit -m "chore(site): release $(K8S_TAG) [skip ci]"; \
	  echo "· 已提交（尚未推送）"; \
	fi

site-release-mirror: ## Push main to GitHub and mirror it to GitLab for ArgoCD
	@set -e; \
	echo "== 推送到 GitHub 与 GitLab =="; \
	git push origin main; \
	if git remote get-url $(GITLAB_REMOTE) >/dev/null 2>&1; then \
	  git push $(GITLAB_REMOTE) main; \
	  echo "· 已镜像到 $(GITLAB_REMOTE)"; \
	else \
	  echo "✗ 缺 $(GITLAB_REMOTE) remote（git remote add $(GITLAB_REMOTE) git@gitlab.com:$(GITLAB_REPO).git）—— ArgoCD 看不到这次发布"; \
	  exit 1; \
	fi

site-release: site-release-check site-release-gate site-release-build site-release-push site-release-write site-release-mirror ## 本机发布全流程（TCR + 两站 + GitLab）
	@echo "== 发布完成 =="; \
	echo "· 镜像: $(K8S_IMAGE):$$(cat target/site-image.digest 2>/dev/null || echo '?')"; \
	echo "· ArgoCD 会在下一次同步时拉取 GitLab main 的新 tag"; \
	echo "· 校验: kubectl -n virgo rollout status deploy/virgo --timeout=180s"

site-release-pages: site-release-check site-release-build pages-deploy pages-deploy-eo ## 只发 Cloudflare/EdgeOne（不动集群）


# virgo.apikv.com：把静态站打进镜像，部署到 k1 集群，经 default/cilium-gateway
# 的 https 监听提供；Pangolin 资源把该域名转到 10.10.31.240:443（保留 Host）。
site-image: site-build
	docker buildx build --platform linux/amd64 -f web/deploy/k8s/Dockerfile \
	  -t $(K8S_IMAGE):$(K8S_TAG) --push web

# 立即部署（bootstrap / 回滚用）。日常发布走 CI：CI 回写 values-prod.yaml，
# ArgoCD 从 Git 同步。手工 helm 升级后，ArgoCD 下次同步会以 Git 里的 tag 为准。
k8s-deploy: site-image ## Deploy the landing site to the k1 cluster now
	kubectl apply -f deploy/argocd/namespace.yaml
	helm upgrade --install virgo $(CHART_DIR) -n virgo \
	  -f $(CHART_DIR)/values.yaml -f $(CHART_DIR)/values-prod.yaml \
	  --set web.image.tag=$(K8S_TAG) --wait --timeout 5m
	kubectl -n virgo rollout status deploy/virgo --timeout=180s

# 注册 ArgoCD Application；之后 main 分支的 values 变化由 ArgoCD 自动同步。
argo-apply: ## Register the ArgoCD project and application
	kubectl apply -f deploy/argocd/namespace.yaml
	kubectl apply -f deploy/argocd/project.yaml
	kubectl apply -f deploy/argocd/application.yaml

# 赞助收款 API（生产凭据，见 verification-log 2026-11-12）。镜像构建
# 上下文是 apps/sponsor-api/。buildx 的 tag 不允许带 digest，所以回写
# values-prod 用 "<sha>@sha256:<digest>" 时不要把整个值传给本目标。
sponsor-image:
	docker buildx build --platform linux/amd64 -f apps/sponsor-api/deploy/Dockerfile \
	  -t $(SPONSOR_IMAGE):$(SPONSOR_TAG) --push apps/sponsor-api

# helm 安装/升级（bootstrap / 回滚用），只改集群不构建镜像：SPONSOR_TAG
# 允许 "<sha>@sha256:<digest>"，但镜像必须已经推送到 TCR。日常发布与
# virgo 站一样走 Git：回写 values-prod.yaml 的 tag，ArgoCD 自动同步
# （deploy.yml 的 gitops job 会把 main 镜像到 GitLab）。
sponsor-k8s-deploy:
	helm upgrade --install sponsor-api $(SPONSOR_CHART_DIR) -n virgo \
	  -f $(SPONSOR_CHART_DIR)/values.yaml -f $(SPONSOR_CHART_DIR)/values-prod.yaml \
	  --set api.image.tag=$(SPONSOR_TAG) --wait --timeout 5m
	kubectl -n virgo rollout status deploy/sponsor-api --timeout=180s

sponsor-argo-apply: ## Register the sponsor-api ArgoCD application
	kubectl apply -f deploy/argocd/application-sponsor-api.yaml

# 链接库同步服务（todo namespace，todo-sync.apikv.com）。一次性前置：
#   make sync-secret     创建命名空间与公钥 Secret（决策⑩：共享 token 退役，
#                        公钥取 virgo-auth 私钥文件的末 32 字节）
sync-secret:
	kubectl get namespace $(SYNC_NAMESPACE) >/dev/null 2>&1 || kubectl create namespace $(SYNC_NAMESPACE)
	@if kubectl -n $(SYNC_NAMESPACE) get secret todo-sync-token >/dev/null 2>&1; then \
	  echo "secret todo-sync-token 已存在，跳过（不覆盖）"; \
	else \
	  pubkey=$$(kubectl -n $(AUTH_NAMESPACE) exec deploy/virgo-auth -- \
	    tail -c 32 /etc/virgo-auth/token.ed25519 | base64) && \
	  kubectl -n $(SYNC_NAMESPACE) create secret generic todo-sync-token \
	    --from-literal=SYNC_TOKEN_PUBKEY="$$pubkey"; \
	fi

sync-image: ## Build & push the virgo-sync image to TCR (amd64)
	docker buildx build --platform linux/amd64 -f crates/sync-server/deploy/Dockerfile \
	  -t $(SYNC_IMAGE):$(SYNC_TAG) --push .

# 一次性回归用：todo-sync 已由 ArgoCD 管理，日常发布改 values-prod 的
# api.image.tag 并推 GitLab main；这里再跑 helm 会和 Argo 互相覆盖。
sync-k8s-deploy: sync-image ## Emergency only: helm deploy (ArgoCD owns it now)
	helm upgrade --install todo-sync $(SYNC_CHART_DIR) -n $(SYNC_NAMESPACE) --create-namespace \
	  -f $(SYNC_CHART_DIR)/values.yaml -f $(SYNC_CHART_DIR)/values-prod.yaml \
	  --set api.image.tag=$(SYNC_TAG) --wait --timeout 5m
	kubectl -n $(SYNC_NAMESPACE) rollout status deploy/todo-sync --timeout=180s

# 注册 ArgoCD Application；之后 main 的 values-prod.yaml 变化由 ArgoCD 自动同步。
# 前置：make sync-secret 已建好 todo-sync-token。
sync-argo-apply: ## Register the todo-sync ArgoCD application
	kubectl apply -f deploy/argocd/project.yaml
	kubectl apply -f deploy/argocd/application-todo-sync.yaml

site-deploy: pages-deploy pages-deploy-eo k8s-deploy ## Deploy the landing site to all three origins

# 发布产物（决策⑦下载策略）。产物落三处：站点 git（三端 CI 构建源，唯一完整副本）、
# EdgeOne 边缘（官方下载链接指向这里，随 makers 部署分发）、对象存储桶（私有冷备）。
# 下载统一指向边缘绝对 URL：主站经 Pangolin 隧道实测 ~0.6 MB/s，边缘 ~3.4 MB/s。
# 产物路径 dl/releases/<version>/<file> 与桶对象键保持一致（借 Scorpius 的命名规则）。
# 桶凭据在 Scorpius/.env（S3_ENDPOINT/S3_BUCKET/S3_ACCESS_KEY/S3_SECRET_KEY），
# 上传工具复用 Scorpius 的 cmd/cosput（S3/MinIO 协议）；两者都不在本仓库内。
SCORPIUS_DIR  ?= $(HOME)/lens077/Scorpius
COSPUT_DIR    ?= $(SCORPIUS_DIR)/server/cmd/cosput
COSPUT_ENV    ?= $(SCORPIUS_DIR)/.env
BUCKET_PREFIX ?= releases-virgo/$(VERSION)
STAGE_DIR     ?= target/site-downloads

release-stage: ## 把构建产物 staged 进 web/public/dl/releases/$(VERSION)（随 git 提交）
	@stage="$(STAGE_DIR)"; dest="web/public/dl/releases/$(VERSION)"; \
	 ls "$$stage"/*.app.zip "$$stage"/*.tar.gz >/dev/null 2>&1 \
	   || { echo "release-stage: $$stage 里没有产物 —— 先构建（docs/macos-release.md「未签名公开分发」第 1 步）"; exit 1; }; \
	 mkdir -p "$$dest"; \
	 cp "$$stage"/*.app.zip "$$stage"/*.tar.gz "$$stage/SHA256SUMS" "$$dest/"; \
	 echo "已 staged："; ls -lh "$$dest"; \
	 echo "下一步：确认 web/src/content.*.mjs 的 dl 常量版本一致 → 提交 → make site-deploy"

bucket-push: ## 冷备：产物推到对象存储桶（手动执行，复用 Scorpius cosput 与 .env）
	@test -d "$(COSPUT_DIR)" || { echo "bucket-push: 找不到 cosput（$(COSPUT_DIR)）；SCORPIUS_DIR=… 指向 Scorpius 检出"; exit 1; }
	@test -f "$(COSPUT_ENV)" || { echo "bucket-push: 缺凭据文件 $(COSPUT_ENV)（S3_ENDPOINT/S3_BUCKET/S3_ACCESS_KEY/S3_SECRET_KEY）"; exit 1; }
	@files="$(CURDIR)/web/public/dl/releases/$(VERSION)"; \
	 ls "$$files"/*.app.zip "$$files"/*.tar.gz >/dev/null 2>&1 \
	   || { echo "bucket-push: $$files 里没有产物 —— 先 make release-stage"; exit 1; }; \
	 cd "$(SCORPIUS_DIR)/server" && set -a && . "$(COSPUT_ENV)" && set +a && \
	 go run ./cmd/cosput -prefix "$(BUCKET_PREFIX)" "$$files"/*; \
	 echo "已推送 $(BUCKET_PREFIX)/（桶保持私有，冷备用途）"

# Trae 部署平台（预览/分享）：把 web/dist 发成可访问站点。首次运行新建
# 「$(TRAE_SITE_NAME)」，之后按站点名复用（也可 TRAE_SITE_ID=<id> 指定）。
# 发布前先跑 CLI 的 check 预检权限与运行时上下文；站点上已有进行中的部署时只提示，
# 不会并发创建。CLI 只在 Trae 会话的终端里可用，会话外的 shell 会在预检处失败。
trae-deploy: site-build ## Publish the landing site to the Trae deployment platform
	@TRAE_DEPLOY="$(TRAE_CLI)" TRAE_SITE_NAME="$(TRAE_SITE_NAME)" TRAE_SITE_ID="$(TRAE_SITE_ID)" \
	  TRAE_ACCESS="$(TRAE_ACCESS)" TRAE_APP_TAGS="$(TRAE_APP_TAGS)" ./scripts/deploy-site-trae.sh
