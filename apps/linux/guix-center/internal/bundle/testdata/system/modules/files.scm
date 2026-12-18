(use-modules (gnu system file-systems))

(define %file-systems
  (cons (file-system
          (mount-point "/")
          (device (file-system-label "bundle-root"))
          (type "ext4"))
        %base-file-systems))
