(define %net-settings
  `((host-name . "laptop") (cpu-vendor . intel) (kernel-arguments . "quiet")))

(operating-system
  (host-name "x")
  (services
   (append (list (service dhcpcd-service-type)) %base-services))
  (file-systems (cons* (file-system
                         (mount-point "/")
                         (device "/dev/sda1")
                         (type "ext4")) %base-file-systems)))
