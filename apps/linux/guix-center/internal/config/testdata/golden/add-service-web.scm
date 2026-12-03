;;; Web 服务（没有 use-modules，用来测自动补齐）。
(use-modules (gnu services web))

(define %web-services
  (list
   ;; 说明：Nginx 暂时停用
   ;; (service nginx-service-type
   ;;          (nginx-configuration))
   (service fcgiwrap-service-type)
   (service nginx-service-type)))
