;;; 收敛后的包集合：规格锚点加替换包锚点。
(use-modules (gnu))

;;; 仓库内定义的替换包。
(define my-fix
  (package
   (name "blue-fix")
   (version "1.0")
   (source #f)
   (build-system trivial-build-system)
   (synopsis "replace the stock package")
   (description "replace the stock package")
   (home-page #f)
   (license #f)))

(define %system-packages
  (append (specifications->packages '("a" "b:doc" "c"))
          (list my-fix)))
