;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: LicenseRef-MITNC-1.0

;;; Guix Center 的开发期包定义（monorepo channel 的模块，源码取当前检出）。
;;;
;;; 在仓库根执行：
;;;   guix build -L modules guix-center        构建当前检出
;;;   guix shell -D -L modules guix-center    包的开发环境（inputs 与 native-inputs）
;;;
;;; 源码取自当前 git 检出，tracked-file-predicate 只收已跟踪的文件，所以新文件先提交再构建。
;;; 固定版本的正式包定义在 jeans channel；构建流程见 docs/PACKAGING.md。

(define-module (monorepo packages guix-center)
  #:use-module (ice-9 match)
  #:use-module (json parser)
  #:use-module (guix packages)
  #:use-module (guix gexp)
  #:use-module (monorepo utils)
  #:use-module (guix download)
  #:use-module (guix utils)
  #:use-module (guix build-system go)
  #:use-module (gnu packages bash)
  #:use-module (gnu packages compression)
  #:use-module (gnu packages gl)
  #:use-module (gnu packages glib)
  #:use-module (gnu packages golang)
  #:use-module (gnu packages gnome)
  #:use-module (gnu packages gtk)
  #:use-module (gnu packages version-control))

(define %source-dir (project-directory "apps/linux/guix-center"))

(define %mygokit-dir (project-directory "packages/go/mygokit"))

(define %mygokit-source
  (local-file %mygokit-dir
              "mygokit-src"
              #:recursive? #t
              #:select? (tracked-file-predicate %mygokit-dir)))

(define %metadata
  (call-with-input-file (in-vicinity %source-dir "mygo.json")
    json->scm))

(define %version (assoc-ref %metadata "version"))

(define %ldflags
  (string-append "-s -w"
                 " -X 'github.com/egoist/mygo.packageName="
                 (assoc-ref %metadata "name") "'"
                 " -X github.com/egoist/mygo.packageVersion=" %version
                 " -X github.com/egoist/mygo.packageIdentifier="
                 (assoc-ref %metadata "identifier")))

;;; Linux 构建闭包里的全部 Go 模块（CGO_ENABLED=0 go list -deps ./ ./cmd/guix-center-helper
;;; 的 Module 集合），版本与 go.mod 一致，第三列是 proxy.golang.org 模块 zip 的 sha256
;;; （guix hash <zip>）。go-build-system 以 GOPATH 模式编译，构建期把它们解包到
;;; $GOPATH/src 下；是真实文件而不是 union 的符号链接，mygo 的 go:embed 读得到。
;;; go.mod 里其余 indirect 模块只出现在模块图里，不参与编译，不必下载。
(define %go-modules
  '(("github.com/egoist/mygo" "v1.0.0-beta.20"
     "00cgp2af4qmrmwdjxhxbdrpxlv8zz16xdy1crdzg8hndv88v4baa")
    ("github.com/ebitengine/purego" "v0.11.3"
     "1hkpbxwxf62xy24dwi0plrff3gql31xz1wj81fdb4qn68qr46jvr")
    ("github.com/go-text/typesetting" "v0.3.5"
     "1fmlzlsv7nvzvcw0v9iclvpgbfq46rkhcz0iff8dyayghv8976ys")
    ("golang.org/x/image" "v0.49.0"
     "1h2cx0gm0kqv7wkh23w88f2gyiick8wba8k2k9hs8wr9i07azfyw")
    ("golang.org/x/text" "v0.45.0"
     "1811hl0gn9a8h1sfc9wyky3pavzn27fzb7gc805j5ixa5hfcg3sl")))

;;; 一个 Go 模块的 origin：proxy.golang.org 的模块 zip，顶层目录是 <模块>@<版本>。
(define (go-module-origin path version hash)
  (origin
    (method url-fetch)
    (uri (string-append "https://proxy.golang.org/" path "/@v/" version ".zip"))
    (file-name (string-append (string-join (string-split path #\/) "-") "-"
                              version ".zip"))
    (sha256 (base32 hash))))

;;; 构建侧的表：(模块路径 版本 zip 的 store 路径)。
(define %go-module-archives
  (map (lambda (entry)
         (match entry
           ((path version hash)
            (list path version
                  (go-module-origin path version hash))))) %go-modules))

;;; 解包 Go 模块、编译主程序与助手、安装 policy/desktop/图标、包 wrapper。
(define %phases
  #~(modify-phases %standard-phases
      ;; 标准 check 阶段在只读的 /homeless-shelter 下跑，而 deploy 的作业日志与
      ;; priv 的会话测试都要在 HOME 下建目录。测试跑在构建目录里。
      (add-before 'check 'writable-home
        (lambda _
          (setenv "HOME" (getcwd))))
      ;; 沙箱里没有 /bin/sh：这几份测试在运行时写夹具脚本并 fork/exec，shebang 改成
      ;; 包输入的 sh，否则报 ENOENT。其余测试只写文件不执行，改到它们会连产物里的
      ;; shebang 预期值一起改掉。
      (add-before 'check 'shebang-for-sandbox
        (lambda* (#:key inputs import-path #:allow-other-keys)
          (let ((sh (search-input-file inputs "/bin/sh"))
                (src (string-append "src/" import-path "/")))
            (for-each (lambda (file)
                        (substitute* file
                          (("#!/bin/sh") (string-append "#!" sh))))
                      (list (string-append src "cli/e2e_test.go")
                            (string-append src "internal/app/channel_parallel_test.go")
                            (string-append src "internal/deploy/runner_test.go")
                            (string-append src "internal/deploy/tree_test.go")
                            (string-append src "internal/plugin/env_test.go")
                            (string-append src "internal/plugin/plugin_test.go")
                            (string-append src "internal/priv/session_test.go")
                            (string-append src "internal/testenv/testenv.go"))))))
      (add-before 'build 'unpack-go-modules
        (lambda _
          ;; 真实文件解包到 $GOPATH/src/<模块路径>，供 GOPATH 模式编译。
          (for-each (lambda (entry)
                      (let* ((module (car entry))
                             (version (cadr entry))
                             (archive (caddr entry))
                             (scratch (string-append "go-modules/"
                                                     (basename module)))
                             ;; 模块 zip 的顶层目录是 <模块路径>@<版本>。
                             (top (string-append scratch "/" module "@"
                                                 version))
                             (dest (string-append (getenv "GOPATH") "/src/"
                                                  module)))
                        (mkdir-p scratch)
                        (invoke "unzip" "-q" archive "-d" scratch)
                        (mkdir-p (dirname dest))
                        (rename-file top dest)))
                    '#$%go-module-archives)))
      ;; go.mod 的 replace 指向仓库内共享 Go 模块 mygokit；GOPATH 模式不走
      ;; replace，把同仓源码放到 replace 对应的 import-path 下。
      (add-after 'unpack-go-modules 'copy-mygokit
        (lambda _
          (let ((dest (string-append (getenv "GOPATH")
                                     "/src/github.com/shinebreaker/monorepo/packages/go/mygokit")))
            (mkdir-p (dirname dest))
            (copy-recursively #$%mygokit-source dest))))
      (replace 'build
        (lambda* (#:key import-path build-flags parallel-build?
                  #:allow-other-keys)
          ;; GOPATH 模式（GO111MODULE=off）与 GOBIN 已由 setup-go-environment 设好；
          ;; 无 cgo 是 MyGo 的硬约束。
          (setenv "CGO_ENABLED" "0")
          (setenv "GOFLAGS" "-v")
          (setenv "GOMAXPROCS"
                  (number->string (if parallel-build?
                                      (parallel-job-count) 1)))
          ;; 主程序与特权助手两个 main 包。
          (apply invoke
                 "go"
                 "install"
                 "-trimpath"
                 (string-append "-ldflags="
                                #$%ldflags)
                 (append build-flags
                         (list import-path
                               (string-append import-path
                                              "/cmd/guix-center-helper"))))))
      ;; Go 工具链自决 linkage，产物没有 RUNPATH。
      (delete 'validate-runpath)
      (replace 'install
        (lambda* (#:key outputs inputs import-path #:allow-other-keys)
          (let* ((out (assoc-ref outputs "out"))
                 (bin (string-append out "/bin"))
                 (libexec (string-append out "/libexec"))
                 (share (string-append out "/share"))
                 (app (string-append bin "/guix-center"))
                 (helper (string-append bin "/guix-center-helper"))
                 (resources (string-append (getenv "GOPATH") "/src/"
                                           import-path "/resources"))
                 ;; desktop 与 polkit 模板是打包输入，不随应用发布，所以不在 resources。
                 (packaging (string-append (getenv "GOPATH") "/src/"
                                           import-path "/packaging"))
                 (policy
                  "/io.github.shinebreaker.guixcenter.privileged.policy")
                 (desktop "/guix-center.desktop")
                 (lib-dirs (search-path-as-list '("lib")
                                                (map (lambda (label)
                                                       (assoc-ref inputs label))
                                                     '("glib" "gtk" "pango"
                                                       "cairo" "harfbuzz"
                                                       "gdk-pixbuf"))))
                 (share-dirs (search-path-as-list '("share")
                                                  (map (lambda (label)
                                                         (assoc-ref inputs
                                                                    label))
                                                       '("glib" "gtk"
                                                         "gsettings-desktop-schemas")))))
            (unless (and (file-exists? app)
                         (file-exists? helper))
              (error
               "go install 没有产出 bin/guix-center 与 bin/guix-center-helper"))
            ;; polkit 动作：pkexec 只放行 exec.path 指向的程序，所以写助手的真实路径。
            (let ((actions (string-append share "/polkit-1/actions")))
              (mkdir-p actions)
              (copy-file (string-append packaging policy)
                         (string-append actions policy))
              (substitute* (string-append actions policy)
                (("@HELPER@" _)
                 helper))
              ;; desktop 文件：Exec 改写成 wrapper 的绝对路径。
              (let ((entry (string-append share
                                          "/applications/guix-center.desktop")))
                (mkdir-p (dirname entry))
                (copy-file (string-append packaging desktop) entry)
                (substitute* entry
                  (("^Exec=guix-center$" _)
                   (string-append "Exec=" app))))
              ;; hicolor 主题登记的 256、512 与 scalable 三档。
              (for-each (lambda (size)
                          (let ((dir (string-append share
                                                    "/icons/hicolor/"
                                                    size
                                                    "x"
                                                    size
                                                    "/apps")))
                            (mkdir-p dir)
                            (copy-file (string-append resources "/icon-" size
                                                      ".png")
                                       (string-append dir "/guix-center.png"))))
                        '("256" "512"))
              (let ((scalable (string-append share
                                             "/icons/hicolor/scalable/apps")))
                (mkdir-p scalable)
                (copy-file (string-append resources "/icon.svg")
                           (string-append scalable "/guix-center.svg")))
              ;; GTK 从实际可执行文件取 app id。保留 guix-center 这个 basename。
              (mkdir-p libexec)
              (rename-file app (string-append libexec "/guix-center"))
              (symlink helper (string-append libexec "/guix-center-helper"))
              (symlink (string-append libexec "/guix-center") app)
              (wrap-program app
                #:sh #$(file-append bash-minimal "/bin/sh")
                `("LD_LIBRARY_PATH" ":" prefix ,lib-dirs)
                `("XDG_DATA_DIRS" ":" prefix ,share-dirs))))))))

(define %arguments
  (list #:import-path "github.com/shinebreaker/guix-center"
        ;; go-build-system 的默认 go 是 1.26，go.mod 要求 1.27.3。
        #:go go-1.27
        #:install-source? #f
        #:phases %phases))

(define-public guix-center
  (package
    (name "guix-center")
    (version %version)
    (source
     (local-file %source-dir
                 "guix-center-checkout"
                 #:recursive? #t
                 #:select? (tracked-file-predicate %source-dir)))
    (build-system go-build-system)
    (arguments
     %arguments)
    (native-inputs (list git-minimal unzip))
    (inputs (list bash-minimal
                  glib
                  gtk
                  pango
                  cairo
                  harfbuzz
                  gdk-pixbuf
                  gsettings-desktop-schemas))
    (home-page "https://github.com/shinebreaker/guix-center")
    (synopsis
     "Control center for Guix System with a native graphical interface")
    (description
     "Guix Center is a control center for Guix System.  It shows and edits the
operating-system and home configuration as Scheme, adds packages, services
and channels from an online catalog, applies the configuration to the Home
and the system, compares any two generations and rolls back.  Privileged
operations run through a helper that only accepts whitelisted commands and is
authorized by polkit, or by a password dialog when polkit is unavailable.")
    (license mitnc-1.0)))
