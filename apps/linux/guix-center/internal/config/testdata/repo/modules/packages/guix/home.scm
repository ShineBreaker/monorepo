;;; Home 基础软件包。
(define %home-base-packages
  (specifications->packages '("hello")))

;;; Home 应用。
(define %home-apps-packages
  (list ripgrep fd))
