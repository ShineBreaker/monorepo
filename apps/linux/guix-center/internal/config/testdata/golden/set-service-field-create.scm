(use-modules (gnu))

(define %service-edit-services
  (list (service demo-service-type
                 (demo-configuration
                  (port 22)
                  (enabled #t)))
        (service demo-service-type
                 (demo-configuration
                  (port 2222)
                  ;; ports are examples
                  #| keep this block at the end |#
                  ))
        (service bare-service-type
          (bare-configuration
            (name "unit")))
        (service flat-service-type (flat-configuration (alpha 1)))
        (service no-field-service-type
                 (no-field-configuration
                  #| nothing configured yet |#
                  ))
        (simple-service 'demo-service-type)
        (service odd-service-type (odd-configuration) (second-configuration))
        (service raw-service-type raw-configuration)))
