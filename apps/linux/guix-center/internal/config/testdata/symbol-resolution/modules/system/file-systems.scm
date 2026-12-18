;;; 挂载表：file-system 记录与指向记录的符号混在同一个 append 里。
(define %tmpfs
  (list (file-system
         (mount-point "/")
         (device "tmpfs")
         (type "tmpfs")
         (check? #f))
        (file-system
         (mount-point "/var/lock")
         (device "tmpfs")
         (type "tmpfs")
         (check? #f))))

(define %data-filesystem
  (file-system
   (mount-point "/data")
   (device "label")
   (type "btrfs")))

(define %file-systems-config
  (append %tmpfs
          (list %data-filesystem)
          %base-file-systems))
