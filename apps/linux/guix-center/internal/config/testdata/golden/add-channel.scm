(append (list (channel
               (inherit (car %default-channels))
               (name "guix")
               (branch "master"))
              (channel (name "nonguix") (url "https://gitlab.com/nonguix/nonguix") (branch "master")))
        %default-channels)
