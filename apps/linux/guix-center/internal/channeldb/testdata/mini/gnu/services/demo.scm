;;; Mini channel: services.
(define-module (gnu services demo))

(define-record-type* <demo-configuration>
  demo-configuration make-demo-configuration
  demo-configuration?
  (package demo-configuration-package
           (default openssh))
  (port demo-configuration-port
        (default 22))
  (enable? demo-configuration-enable?
           (default #t))
  (extra demo-configuration-extra))

(define-record-type* <helper-record>
  helper-record make-helper-record
  helper-record?
  (value helper-record-value (default 1)))

(define-configuration demo-ng-configuration
  (host
   (string "localhost")
   "The host to listen on.")
  (port
   (integer 2222)
   "The port to listen on.")
  (names
   (list-of-strings '("alpha" "beta"))
   "Names to serve.")
  (flag
   maybe-boolean
   "Whether the demo is enabled.")
  (service-name
   (symbol 'demo)
   "The Shepherd service name."
   empty-serializer))
