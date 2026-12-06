(define-module (test sample)
  #:use-module (gnu))

;; A comment block.
;; Second line.
(define %my-services
  (append (list (service openssh-service-type
                         (openssh-configuration (password-authentication? #f)
                                                (permit-root-login 'prohibit-password)))
                (service tailscale-service-type
                         (tailscale-configuration (verbosity 1))))
          %base-services))

(define x
  (let* ((a 1)
         (b 2))
    (+ a b)))
