;;; 不是副本集合：lambda 体不是 service/file-system，或清单是变量。
(define %console-titles
  (map (lambda (tty) (string-append tty "-console"))
       '("tty2" "tty3")))

(define %data-dirs '("Downloads" "Music"))

;;; 清单是变量，模型看不到它有几个实例。
(define %variable-mounts
  (map (lambda (dirs) (file-system (mount-point dirs)))
       %data-dirs))
