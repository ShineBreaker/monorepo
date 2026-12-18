;;; 绑定的 home 目录：每个目录一条 file-system 记录。
(define %bind-mounts
  (map (lambda (dirs)
         (file-system
          (mount-point (string-append "/home/user/" dirs))
          (device (string-append "/data/" dirs))
          (type "none")))
       (list "Downloads" "Music")))
