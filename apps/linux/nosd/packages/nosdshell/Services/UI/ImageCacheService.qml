pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import "../../Helpers/sha256.js" as Checksum
import qs.Commons
import qs.Services.Compositor

Singleton {
  id: root

  // -------------------------------------------------
  // Public Properties
  // -------------------------------------------------
  property bool imageMagickAvailable: false
  // Entry point of the detected ImageMagick: "magick" (IM 7) or "convert"
  // (IM 6, what Guix ships). Set by checkMagickProcess.
  property string imageMagickBin: ""
  property bool blurToolAvailable: false
  property string blurToolPath: ""
  property bool initialized: false
  property bool _directoriesChecked: false
  property bool _directoriesReady: false
  property bool _imageMagickChecked: false
  property bool _cleanupStarted: false
  property var _cacheSizeProcess: null

  // Cache directories
  readonly property string baseDir: Settings.cacheDir + "images/"
  readonly property string wpThumbDir: baseDir + "wallpapers/thumbnails/"
  readonly property string wpLargeDir: baseDir + "wallpapers/large/"
  readonly property string wpBlurredDir: baseDir + "wallpapers/blurred/"
  readonly property string notificationsDir: baseDir + "notifications/"
  readonly property string contributorsDir: baseDir + "contributors/"
  // Keep all generated image variants bounded while allowing large wallpaper caches.
  readonly property real maxCacheBytes: 2.0 * 1024 * 1024 * 1024

  // Supported image formats - extended list when ImageMagick is available
  readonly property var basicImageFilters: ["*.jpg", "*.jpeg", "*.png", "*.gif", "*.bmp"]
  readonly property var extendedImageFilters: ["*.jpg", "*.jpeg", "*.png", "*.gif", "*.bmp", "*.webp", "*.avif", "*.heic", "*.heif", "*.tiff", "*.tif", "*.pnm", "*.pgm", "*.ppm", "*.pbm", "*.svg", "*.svgz", "*.ico", "*.icns", "*.jxl", "*.jp2", "*.j2k", "*.exr", "*.hdr", "*.dds", "*.tga"]
  readonly property var imageFilters: imageMagickAvailable ? extendedImageFilters : basicImageFilters

  // Check if a file format needs conversion (not natively supported by Qt)
  function needsConversion(filePath) {
    const ext = "*." + filePath.toLowerCase().split('.').pop();
    return !basicImageFilters.includes(ext);
  }

  // -------------------------------------------------
  // Internal State
  // -------------------------------------------------
  property var pendingRequests: ({})
  // Notification cache PNGs are owned by NotificationService rows: a history
  // row or a live popup keeps rendering its file, and an in-flight request in
  // this service hands the same path to a row when it completes. The owner
  // publishes a predicate here at startup; without it every file is treated as
  // still in use (an orphan PNG is cheaper than a dangling row).
  property var notificationCacheInUse: null
  // Notification cache paths whose unlink is in flight, each with the requests
  // waiting for it. `rm` is a child process, so the file can still exist for a
  // few milliseconds after the decision: a request that arrives in that window
  // waits for the unlink to settle instead of being handed a path that is
  // about to disappear.
  property var notificationUnlinking: ({})
  property var fallbackQueue: []
  property bool fallbackProcessing: false

  // Process queues to prevent "too many open files" errors
  property var utilityProcessQueue: []
  property int runningUtilityProcesses: 0
  readonly property int maxConcurrentUtilityProcesses: 16

  // Separate queue for heavy ImageMagick processing (lower concurrency)
  property var imageMagickQueue: []
  property int runningImageMagickProcesses: 0
  readonly property int maxConcurrentImageMagickProcesses: 4

  // -------------------------------------------------
  // Signals
  // -------------------------------------------------
  signal cacheHit(string cacheKey, string cachedPath)
  signal cacheMiss(string cacheKey)
  signal processingComplete(string cacheKey, string cachedPath)
  signal processingFailed(string cacheKey, string error)

  // -------------------------------------------------
  // Initialization
  // -------------------------------------------------
  function init() {
    Logger.i("ImageCache", "Service started");
    createDirectoriesProcess.running = true;
    checkMagickProcess.running = true;
    checkBlurProcess.running = true;
  }

  function updateInitialized() {
    if (!_directoriesChecked || !_directoriesReady || !_imageMagickChecked || _cleanupStarted)
      return;
    _cleanupStarted = true;
    initialized = true;
    cleanupOldCache();
  }

  Process {
    id: createDirectoriesProcess
    command: ["mkdir", "-p", root.wpThumbDir, root.wpLargeDir, root.wpBlurredDir, root.notificationsDir, root.contributorsDir]
    running: false
    onExited: function (exitCode) {
      root._directoriesChecked = true;
      root._directoriesReady = exitCode === 0;
      root.updateInitialized();
      if (!root._directoriesReady)
        Logger.e("ImageCache", "Failed to create cache directories");
    }
  }

  function cleanupOldCache() {
    // notificationsDir is deliberately absent: its files are owned by
    // NotificationService rows (history entries persist across sessions and
    // keep rendering their cached PNG), so that service sweeps stale
    // notification images itself with the references applied. An unconditional
    // `find -mtime +15 -delete` here unlinked a cached PNG two history rows
    // still pointed at.
    const dirs = [wpThumbDir, wpLargeDir, wpBlurredDir, contributorsDir];
    dirs.forEach(function (dir) {
      Quickshell.execDetached(["find", dir, "-type", "f", "-mtime", "+15", "-delete"]);
    });
    pruneCacheBySize();
    Logger.d("ImageCache", "Cleanup triggered for files older than 15 days and caches over 2 GiB");
  }

  function pruneCacheBySize() {
    if (_cacheSizeProcess)
      return;

    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["find", ${JSON.stringify(baseDir)}, "-type", "f", "-printf", ${JSON.stringify("%T@\t%s\t%p\n")}]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    const processObject = Qt.createQmlObject(processString, root, "ImageCacheSizeScan");
    _cacheSizeProcess = processObject;

    processObject.exited.connect(function (exitCode) {
      if (exitCode !== 0) {
        _cacheSizeProcess = null;
        processObject.destroy();
        return;
      }

      const files = processObject.stdout.text.split("\n").reduce(function (result, line) {
        const fields = line.split("\t");
        if (fields.length < 3)
          return result;

        const mtime = Number(fields[0]);
        const size = Number(fields[1]);
        const path = fields.slice(2).join("\t");
        // Notification images are lifecycle-managed by NotificationService
        // (a history row or live popup keeps its PNG until it releases it).
        // Size-pruning them here unlinked files still on screen, so they are
        // neither deleted nor counted against this budget.
        if (path.startsWith(root.notificationsDir))
          return result;
        if (Number.isFinite(mtime) && Number.isFinite(size) && path)
          result.push({
                        mtime: mtime,
                        size: size,
                        path: path
                      });
        return result;
      }, []);
      _cacheSizeProcess = null;
      processObject.destroy();

      files.sort(function (left, right) {
        return left.mtime - right.mtime;
      });

      let totalBytes = files.reduce(function (total, file) {
        return total + file.size;
      }, 0);
      while (totalBytes > root.maxCacheBytes && files.length > 0) {
        const oldest = files.shift();
        totalBytes -= oldest.size;
        Quickshell.execDetached(["rm", "-f", "--", oldest.path]);
      }
    });

    processObject.running = true;
  }

  Timer {
    id: cacheCleanupTimer
    interval: 3600000
    repeat: true
    running: root.initialized
    onTriggered: root.cleanupOldCache()
  }

  // -------------------------------------------------
  // Public API: Get Thumbnail (384x384)
  // -------------------------------------------------
  function getThumbnail(sourcePath, callback) {
    if (!sourcePath || sourcePath === "") {
      callback("", false);
      return;
    }

    getMtime(sourcePath, function (mtime) {
      const cacheKey = generateThumbnailKey(sourcePath, mtime);
      const cachedPath = wpThumbDir + cacheKey + ".png";

      processRequest(cacheKey, cachedPath, sourcePath, callback, function () {
        if (imageMagickAvailable) {
          startThumbnailProcessing(sourcePath, cachedPath, cacheKey);
        } else {
          queueFallbackProcessing(sourcePath, cachedPath, cacheKey, 384);
        }
      });
    });
  }

  // -------------------------------------------------
  // Wallpaper decode bounds
  // -------------------------------------------------
  // Every wallpaper Image must decode at screen resolution, never at the
  // source file's resolution. A 9310x6074 PNG decodes to ~226 MB, and the
  // shell keeps the background, overview, lock screen and launcher Images
  // alive at the same time; three of them cost ~655 MB. The disk cache is
  // the quality layer, this bound is the memory guard, and it still applies
  // when useOriginalImages or a missing ImageMagick skips the disk cache.
  function wallpaperDecodeSize(screenName, logicalWidth, logicalHeight) {
    const scale = CompositorService.getDisplayScale(screenName);
    return Qt.size(Math.max(1, Math.round(logicalWidth * scale)), Math.max(1, Math.round(logicalHeight * scale)));
  }

  // -------------------------------------------------
  // Public API: Get Large Image (scaled to specified dimensions)
  // -------------------------------------------------
  function getLarge(sourcePath, width, height, callback) {
    if (!sourcePath || sourcePath === "") {
      callback("", false);
      return;
    }

    if (Settings.data.wallpaper.useOriginalImages && !needsConversion(sourcePath)) {
      callback(sourcePath, false);
      return;
    }

    if (!imageMagickAvailable) {
      Logger.d("ImageCache", "ImageMagick not available, using original:", sourcePath);
      callback(sourcePath, false);
      return;
    }

    // Fast dimension check - skip processing if image fits screen AND format is Qt-native
    getImageDimensions(sourcePath, function (imgWidth, imgHeight) {
      const fitsScreen = imgWidth > 0 && imgHeight > 0 && imgWidth <= width && imgHeight <= height;

      if (fitsScreen) {
        // Only skip if format is natively supported by Qt
        if (!needsConversion(sourcePath)) {
          Logger.d("ImageCache", `Image ${imgWidth}x${imgHeight} fits screen ${width}x${height}, using original`);
          callback(sourcePath, false);
          return;
        }
        Logger.d("ImageCache", `Image needs conversion despite fitting screen`);
      }

      // Use actual image dimensions if it fits (convert without upscaling), otherwise use screen dimensions
      const targetWidth = fitsScreen ? imgWidth : width;
      const targetHeight = fitsScreen ? imgHeight : height;

      getMtime(sourcePath, function (mtime) {
        const cacheKey = generateLargeKey(sourcePath, width, height, mtime);
        const cachedPath = wpLargeDir + cacheKey + ".png";

        processRequest(cacheKey, cachedPath, sourcePath, callback, function () {
          startLargeProcessing(sourcePath, cachedPath, targetWidth, targetHeight, cacheKey);
        });
      });
    });
  }

  // -------------------------------------------------
  // Public API: Get Pre-Blurred Wallpaper (exact WxH, via nosd-blur)
  // -------------------------------------------------
  property bool _blurWarned: false

  function getBlurred(sourcePath, width, height, callback) {
    if (!sourcePath || sourcePath === "") {
      callback("", false);
      return;
    }

    if (!blurToolAvailable) {
      if (!_blurWarned) {
        _blurWarned = true;
        Logger.w("ImageCache", "nosd-blur tool not available, pre-blurred wallpapers disabled");
      }
      callback("", false);
      return;
    }

    // wallpaper.blurSigma: 0 = auto (3% of the short edge, DESIGN §4)
    const overrideSigma = Settings.data.wallpaper.blurSigma;
    const sigma = overrideSigma > 0 ? overrideSigma : 0.03 * Math.min(width, height);

    getMtime(sourcePath, function (mtime) {
      const cacheKey = generateBlurredKey(sourcePath, width, height, sigma, mtime);
      const cachedPath = wpBlurredDir + cacheKey + ".png";

      processRequest(cacheKey, cachedPath, sourcePath, callback, function () {
        startBlurProcessing(sourcePath, cachedPath, width, height, sigma, cacheKey);
      });
    });
  }

  function generateBlurredKey(sourcePath, width, height, sigma, mtime) {
    const keyString = sourcePath + "@" + width + "x" + height + "@" + sigma.toFixed(2) + "@" + (mtime || "unknown");
    return Checksum.sha256(keyString);
  }

  function startBlurProcessing(sourcePath, outputPath, width, height, sigma, cacheKey) {
    const tempPath = cacheTempPath(outputPath, cacheKey);
    const srcEsc = sourcePath.replace(/'/g, "'\\''");
    const dstEsc = tempPath.replace(/'/g, "'\\''");
    const toolEsc = blurToolPath.replace(/'/g, "'\\''");

    const command = `'${toolEsc}' '${srcEsc}' '${dstEsc}' --width ${width} --height ${height} --sigma ${sigma.toFixed(2)}`;

    queueImageMagickProcess({
                              command: command,
                              cacheKey: cacheKey,
                              onComplete: function (exitCode, proc) {
                                if (exitCode !== 0) {
                                  const stderrText = proc ? proc.stderr : "";
                                  Logger.e("ImageCache", "nosd-blur failed:", stderrText);
                                  removeTempFile(tempPath);
                                  notifyCallbacks(cacheKey, "", false);
                                } else {
                                  commitCacheFile(tempPath, outputPath, cacheKey, function (committed) {
                                    if (committed) {
                                      Logger.d("ImageCache", "Blurred wallpaper cached:", outputPath);
                                      notifyCallbacks(cacheKey, outputPath, true);
                                    } else {
                                      notifyCallbacks(cacheKey, "", false);
                                    }
                                  });
                                }
                              },
                              onError: function () {
                                removeTempFile(tempPath);
                                notifyCallbacks(cacheKey, "", false);
                              }
                            });
  }

  // -------------------------------------------------
  // Public API: Get Notification Icon (64x64)
  // -------------------------------------------------
  function getNotificationIcon(imageUri, appName, summary, callback) {
    if (!imageUri || imageUri === "") {
      callback("", false);
      return;
    }

    // Resolve bare file path for temp check
    const filePath = imageUri.startsWith("file://") ? imageUri.substring(7) : imageUri;

    // File paths in persistent locations are used directly, not cached
    if ((imageUri.startsWith("/") || imageUri.startsWith("file://")) && !isTemporaryPath(filePath)) {
      callback(imageUri, false);
      return;
    }

    const cacheKey = generateNotificationKey(imageUri, appName, summary);
    const cachedPath = notificationsDir + cacheKey + ".png";

    // Temporary file paths are copied to cache before the source is cleaned up
    if (imageUri.startsWith("/") || imageUri.startsWith("file://")) {
      processRequest(cacheKey, cachedPath, imageUri, callback, function () {
        copyTempFileToCache(filePath, cachedPath, cacheKey);
      });
      return;
    }

    processRequest(cacheKey, cachedPath, imageUri, callback, function () {
      // Notifications always use Qt fallback (image:// URIs can't be read by ImageMagick)
      queueFallbackProcessing(imageUri, cachedPath, cacheKey, 64);
    });
  }

  // Check if a path is in a temporary directory that may be cleaned up
  function isTemporaryPath(path) {
    return path.startsWith("/tmp/");
  }

  // Every generated artifact is a PNG. Keep the suffix on temporary paths:
  // grabToImage().saveToFile() uses it to select an image encoder.
  function cacheTempPath(destPath, cacheKey) {
    const dot = destPath.lastIndexOf(".");
    const slash = destPath.lastIndexOf("/");
    if (dot > slash)
      return destPath.substring(0, dot) + ".tmp-" + cacheKey + destPath.substring(dot);
    return destPath + ".tmp-" + cacheKey + ".png";
  }

  function removeTempFile(path) {
    if (path)
      Quickshell.execDetached(["rm", "-f", "--", path]);
  }

  // Commit a completed cache artifact with rename semantics. ImageMagick and
  // copy operations write a per-request temporary path first, so readers can
  // never observe a partially written PNG at the final cache path.
  function commitCacheFile(tempPath, destPath, cacheKey, callback) {
    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["mv", "-f", "--", ${JSON.stringify(tempPath)}, ${JSON.stringify(destPath)}]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    queueUtilityProcess({
                          name: "CommitCacheFile_" + cacheKey,
                          processString: processString,
                          onComplete: function (exitCode) {
                            if (exitCode !== 0)
                              removeTempFile(tempPath);
                            callback(exitCode === 0);
                          },
                          onError: function () {
                            removeTempFile(tempPath);
                            callback(false);
                          }
                        });
  }

  // Copy a temporary file to the cache directory
  function copyTempFileToCache(sourcePath, destPath, cacheKey) {
    const tempPath = cacheTempPath(destPath, cacheKey);
    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["cp", "--", ${JSON.stringify(sourcePath)}, ${JSON.stringify(tempPath)}]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    queueUtilityProcess({
                          name: "CopyTempFile_" + cacheKey,
                          processString: processString,
                          onComplete: function (exitCode) {
                            if (exitCode === 0) {
                              commitCacheFile(tempPath, destPath, cacheKey, function (committed) {
                                if (committed) {
                                  Logger.d("ImageCache", "Temp file cached:", destPath);
                                  notifyCallbacks(cacheKey, destPath, true);
                                } else {
                                  notifyCallbacks(cacheKey, "", false);
                                }
                              });
                            } else {
                              Logger.w("ImageCache", "Failed to cache temp file:", sourcePath);
                              removeTempFile(tempPath);
                              notifyCallbacks(cacheKey, "", false);
                            }
                          },
                          onError: function () {
                            Logger.e("ImageCache", "Error caching temp file:", sourcePath);
                            removeTempFile(tempPath);
                            notifyCallbacks(cacheKey, "", false);
                          }
                        });
  }

  // -------------------------------------------------
  // Public API: Get Circular Avatar (256x256)
  // -------------------------------------------------
  function getCircularAvatar(url, username, callback) {
    if (!url || !username) {
      callback("", false);
      return;
    }

    // Keep the username hash as a filename prefix so invalidateAvatar() can
    // remove every URL variant after a profile image changes.
    const usernameKey = Checksum.sha256(username);
    const cacheKey = usernameKey + "_" + Checksum.sha256(url);
    const cachedPath = contributorsDir + cacheKey + "_circular.png";

    processRequest(cacheKey, cachedPath, url, callback, function () {
      if (imageMagickAvailable) {
        downloadAndProcessAvatar(url, cachedPath, cacheKey);
      } else {
        // No fallback for circular avatars without ImageMagick
        Logger.w("ImageCache", "Circular avatars require ImageMagick");
        notifyCallbacks(cacheKey, "", false);
      }
    });
  }

  // -------------------------------------------------
  // Cache Key Generation
  // -------------------------------------------------
  function generateThumbnailKey(sourcePath, mtime) {
    const keyString = sourcePath + "@384x384@" + (mtime || "unknown");
    return Checksum.sha256(keyString);
  }

  function generateLargeKey(sourcePath, width, height, mtime) {
    const keyString = sourcePath + "@" + width + "x" + height + "@" + (mtime || "unknown");
    return Checksum.sha256(keyString);
  }

  function generateNotificationKey(imageUri, appName, summary) {
    if (imageUri.startsWith("image://qsimage/")) {
      return Checksum.sha256(appName + "|" + summary);
    }
    return Checksum.sha256(imageUri);
  }

  // -------------------------------------------------
  // Request Processing (with coalescing)
  // -------------------------------------------------
  function processRequest(cacheKey, cachedPath, sourcePath, callback, processFn) {
    // Coalesce onto the request already in flight for this key.
    const inFlight = pendingRequests[cacheKey];
    if (inFlight) {
      inFlight.callbacks.push(callback);
      Logger.d("ImageCache", "Coalescing request for:", cacheKey);
      return;
    }

    // Register BEFORE the asynchronous cache check: the check is a child
    // process, so a deletion decision taken while it runs would see no
    // reference for this key and unlink the very file this request is about to
    // hand out.
    const entry = {
      cacheKey: cacheKey,
      cachedPath: cachedPath,
      sourcePath: sourcePath,
      callbacks: [callback],
      processFn: processFn
    };
    pendingRequests[cacheKey] = entry;
    resumeRequest(entry);
  }

  // Run (or re-run) the cache check of a registered request. Re-entered when an
  // unlink of the same path has settled (see finishNotificationUnlink).
  function resumeRequest(entry) {
    if (pendingRequests[entry.cacheKey] !== entry)
      return;

    const unlinking = notificationUnlinking[notificationPath(entry.cachedPath)];
    if (unlinking) {
      if (unlinking.waiters.indexOf(entry) < 0)
        unlinking.waiters.push(entry);
      return;
    }

    checkFileExists(entry.cachedPath, function (exists) {
      // The request may have been settled while the check ran.
      if (pendingRequests[entry.cacheKey] !== entry)
        return;

      if (exists) {
        Logger.d("ImageCache", "Cache hit:", entry.cachedPath);
        // Drop the slot before invoking the callbacks: a callback may
        // synchronously request the same key again and must create a new entry.
        const callbacks = entry.callbacks;
        delete pendingRequests[entry.cacheKey];
        callbacks.forEach(function (cb) {
          cb(entry.cachedPath, true);
        });
        cacheHit(entry.cacheKey, entry.cachedPath);
        return;
      }

      Logger.d("ImageCache", "Cache miss, processing:", entry.sourcePath);
      cacheMiss(entry.cacheKey);
      entry.processFn();
    });
  }

  function notifyCallbacks(cacheKey, path, success) {
    const request = pendingRequests[cacheKey];
    if (request) {
      // Remove the request before invoking user callbacks. A callback may
      // synchronously request the same key again; it must create a new entry,
      // not be appended to the entry that is about to be discarded.
      delete pendingRequests[cacheKey];
      request.callbacks.forEach(function (cb) {
        cb(path, success);
      });
    }

    if (success) {
      processingComplete(cacheKey, path);
    } else {
      processingFailed(cacheKey, "Processing failed");
    }
  }

  // -------------------------------------------------
  // ImageMagick Processing: Thumbnail
  // -------------------------------------------------
  function startThumbnailProcessing(sourcePath, outputPath, cacheKey) {
    const tempPath = cacheTempPath(outputPath, cacheKey);
    const srcEsc = sourcePath.replace(/'/g, "'\\''");
    const dstEsc = tempPath.replace(/'/g, "'\\''");

    // Use Lanczos filter for high-quality downscaling, subtle unsharp mask, and PNG for lossless output
    const command = `${root.imageMagickBin} '${srcEsc}' -auto-orient -filter Lanczos -resize '384x384^' -gravity center -extent 384x384 -unsharp 0x0.5 '${dstEsc}'`;

    runProcess(command, cacheKey, outputPath, sourcePath, tempPath);
  }

  // -------------------------------------------------
  // ImageMagick Processing: Large
  // -------------------------------------------------
  function startLargeProcessing(sourcePath, outputPath, width, height, cacheKey) {
    const tempPath = cacheTempPath(outputPath, cacheKey);
    const srcEsc = sourcePath.replace(/'/g, "'\\''");
    const dstEsc = tempPath.replace(/'/g, "'\\''");

    // Use Lanczos filter for high-quality downscaling and PNG for lossless output
    const command = `${root.imageMagickBin} '${srcEsc}' -auto-orient -filter Lanczos -resize '${width}x${height}^' '${dstEsc}'`;

    runProcess(command, cacheKey, outputPath, sourcePath, tempPath);
  }

  // -------------------------------------------------
  // ImageMagick Processing: Circular Avatar
  // -------------------------------------------------
  function downloadAndProcessAvatar(url, outputPath, cacheKey) {
    const tempPath = contributorsDir + cacheKey + "_temp.png";
    const tempEsc = tempPath.replace(/'/g, "'\\''");
    const urlEsc = url.replace(/'/g, "'\\''");

    // Download first (uses utility queue since curl/wget are lightweight)
    const downloadCmd = `curl -L -s -o '${tempEsc}' '${urlEsc}' || wget -q -O '${tempEsc}' '${urlEsc}'`;

    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["sh", "-c", ${JSON.stringify(downloadCmd)}]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    queueUtilityProcess({
                          name: "DownloadProcess_" + cacheKey,
                          processString: processString,
                          onComplete: function (exitCode) {
                            if (exitCode !== 0) {
                              Logger.e("ImageCache", "Failed to download avatar for", cacheKey);
                              removeTempFile(tempPath);
                              notifyCallbacks(cacheKey, "", false);
                              return;
                            }
                            // Now process with ImageMagick
                            processCircularAvatar(tempPath, outputPath, cacheKey);
                          },
                          onError: function () {
                            removeTempFile(tempPath);
                            notifyCallbacks(cacheKey, "", false);
                          }
                        });
  }

  function processCircularAvatar(inputPath, outputPath, cacheKey) {
    const tempOutputPath = cacheTempPath(outputPath, cacheKey);
    const srcEsc = inputPath.replace(/'/g, "'\\''");
    const dstEsc = tempOutputPath.replace(/'/g, "'\\''");

    // ImageMagick command for circular crop with alpha
    const command = `${root.imageMagickBin} '${srcEsc}' -resize 256x256^ -gravity center -extent 256x256 -alpha set \\( +clone -channel A -evaluate set 0 +channel -fill white -draw 'circle 128,128 128,0' \\) -compose DstIn -composite '${dstEsc}'`;

    queueImageMagickProcess({
                              command: command,
                              cacheKey: cacheKey,
                              onComplete: function (exitCode) {
                                // Clean up temp file
                                Quickshell.execDetached(["rm", "-f", inputPath]);

                                if (exitCode !== 0) {
                                  Logger.e("ImageCache", "Failed to create circular avatar");
                                  removeTempFile(tempOutputPath);
                                  notifyCallbacks(cacheKey, "", false);
                                } else {
                                  commitCacheFile(tempOutputPath, outputPath, cacheKey, function (committed) {
                                    if (committed) {
                                      Logger.d("ImageCache", "Circular avatar created:", outputPath);
                                      notifyCallbacks(cacheKey, outputPath, true);
                                    } else {
                                      notifyCallbacks(cacheKey, "", false);
                                    }
                                  });
                                }
                              },
                              onError: function () {
                                Quickshell.execDetached(["rm", "-f", inputPath]);
                                removeTempFile(tempOutputPath);
                                notifyCallbacks(cacheKey, "", false);
                              }
                            });
  }

  // -------------------------------------------------
  // Generic Process Runner (with queue for ImageMagick)
  // -------------------------------------------------

  // Queue an ImageMagick process and run it when a slot is available
  function queueImageMagickProcess(request) {
    imageMagickQueue.push(request);
    processImageMagickQueue();
  }

  // Process queued ImageMagick requests up to the concurrency limit
  function processImageMagickQueue() {
    while (runningImageMagickProcesses < maxConcurrentImageMagickProcesses && imageMagickQueue.length > 0) {
      const request = imageMagickQueue.shift();
      runImageMagickProcess(request);
    }
  }

  function processOutput(processObj) {
    return {
      stdout: processObj && processObj.stdout ? processObj.stdout.text : "",
      stderr: processObj && processObj.stderr ? processObj.stderr.text : ""
    };
  }

  // Actually run an ImageMagick process
  function runImageMagickProcess(request) {
    runningImageMagickProcesses++;

    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["sh", "-c", ""]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    try {
      const processObj = Qt.createQmlObject(processString, root, "ImageProcess_" + request.cacheKey);
      let settled = false;
      const settle = function (exitCode, failedToStart) {
        if (settled)
          return;
        settled = true;
        const output = root.processOutput(processObj);
        processObj.destroy();
        runningImageMagickProcesses--;
        try {
          if (failedToStart)
            request.onError("ImageMagick process failed to start");
          else
            request.onComplete(exitCode, output);
        } finally {
          processImageMagickQueue();
        }
      };

      processObj.command = ["sh", "-c", request.command];
      processObj.exited.connect(function (exitCode) {
        // The fork finalizes StdioCollector buffers before emitting exited;
        // snapshot the completed strings before destroying the QML object.
        settle(exitCode, false);
      });
      processObj.runningChanged.connect(function () {
        // FailedToStart clears Process.running without emitting exited. Treat
        // that path as a completed request so one missing binary cannot stall
        // the queue forever.
        if (!processObj.running)
          settle(-1, true);
      });

      processObj.running = true;
    } catch (e) {
      Logger.e("ImageCache", "Failed to create process:", e);
      runningImageMagickProcesses--;
      try {
        request.onError(e);
      } finally {
        processImageMagickQueue();
      }
    }
  }

  function runProcess(command, cacheKey, outputPath, sourcePath, tempPath) {
    queueImageMagickProcess({
                              command: command,
                              cacheKey: cacheKey,
                              onComplete: function (exitCode, proc) {
                                if (exitCode !== 0) {
                                  const stderrText = proc ? proc.stderr : "";
                                  Logger.e("ImageCache", "Processing failed:", stderrText);
                                  removeTempFile(tempPath);
                                  notifyCallbacks(cacheKey, sourcePath, false);
                                } else {
                                  commitCacheFile(tempPath, outputPath, cacheKey, function (committed) {
                                    if (committed) {
                                      Logger.d("ImageCache", "Processing complete:", outputPath);
                                      notifyCallbacks(cacheKey, outputPath, true);
                                    } else {
                                      notifyCallbacks(cacheKey, sourcePath, false);
                                    }
                                  });
                                }
                              },
                              onError: function () {
                                removeTempFile(tempPath);
                                notifyCallbacks(cacheKey, sourcePath, false);
                              }
                            });
  }

  // -------------------------------------------------
  // Qt Fallback Renderer
  // -------------------------------------------------
  PanelWindow {
    id: fallbackRenderer
    implicitWidth: 0
    implicitHeight: 0
    WlrLayershell.exclusionMode: ExclusionMode.Ignore
    WlrLayershell.namespace: "nosdshell-image-cache-renderer"
    color: "transparent"
    mask: Region {}

    Image {
      id: fallbackImage
      property string cacheKey: ""
      property string destPath: ""
      property string tempDestPath: ""
      property int targetSize: 256

      width: targetSize
      height: targetSize
      visible: true
      cache: false
      asynchronous: true
      fillMode: Image.PreserveAspectCrop
      mipmap: true
      antialiasing: true

      onStatusChanged: {
        if (!cacheKey)
          return;

        if (status === Image.Ready) {
          tempDestPath = root.cacheTempPath(destPath, cacheKey);
          grabToImage(function (result) {
            if (result && result.saveToFile(tempDestPath)) {
              root.commitCacheFile(tempDestPath, destPath, cacheKey, function (committed) {
                if (committed) {
                  Logger.d("ImageCache", "Fallback cache created:", destPath);
                  root.notifyCallbacks(cacheKey, destPath, true);
                } else {
                  Logger.e("ImageCache", "Failed to commit fallback cache");
                  root.notifyCallbacks(cacheKey, "", false);
                }
                processNextFallback();
              });
            } else {
              Logger.e("ImageCache", "Failed to save fallback cache");
              root.removeTempFile(tempDestPath);
              root.notifyCallbacks(cacheKey, "", false);
              processNextFallback();
            }
          });
        } else if (status === Image.Error) {
          Logger.e("ImageCache", "Fallback image load failed");
          root.removeTempFile(tempDestPath);
          root.notifyCallbacks(cacheKey, "", false);
          processNextFallback();
        }
      }

      function processNextFallback() {
        cacheKey = "";
        destPath = "";
        tempDestPath = "";
        source = "";

        if (fallbackQueue.length > 0) {
          const next = fallbackQueue.shift();
          // Defer the next load until the cleared source has propagated. This
          // matters when consecutive requests use the same image URI: assigning
          // the same source synchronously would not emit another status change.
          Qt.callLater(function () {
            cacheKey = next.cacheKey;
            destPath = next.destPath;
            targetSize = next.size;
            source = next.sourcePath;
          });
        } else {
          fallbackProcessing = false;
        }
      }
    }
  }

  function queueFallbackProcessing(sourcePath, destPath, cacheKey, size) {
    fallbackQueue.push({
                         sourcePath: sourcePath,
                         destPath: destPath,
                         cacheKey: cacheKey,
                         size: size
                       });

    if (!fallbackProcessing) {
      fallbackProcessing = true;
      const item = fallbackQueue.shift();
      fallbackImage.cacheKey = item.cacheKey;
      fallbackImage.destPath = item.destPath;
      fallbackImage.tempDestPath = "";
      fallbackImage.targetSize = item.size;
      fallbackImage.source = item.sourcePath;
    }
  }

  // -------------------------------------------------
  // Utility Functions (with process queue to prevent fd exhaustion)
  // -------------------------------------------------

  // Queue a utility process and run it when a slot is available
  function queueUtilityProcess(request) {
    utilityProcessQueue.push(request);
    processUtilityQueue();
  }

  // Process queued utility requests up to the concurrency limit
  function processUtilityQueue() {
    while (runningUtilityProcesses < maxConcurrentUtilityProcesses && utilityProcessQueue.length > 0) {
      const request = utilityProcessQueue.shift();
      runUtilityProcess(request);
    }
  }

  // Actually run a utility process
  function runUtilityProcess(request) {
    runningUtilityProcesses++;

    try {
      const processObj = Qt.createQmlObject(request.processString, root, request.name);

      let settled = false;
      const settle = function (exitCode, failedToStart) {
        if (settled)
          return;
        settled = true;
        const output = root.processOutput(processObj);
        processObj.destroy();
        runningUtilityProcesses--;
        try {
          if (failedToStart)
            request.onError("Utility process failed to start");
          else
            request.onComplete(exitCode, output);
        } finally {
          processUtilityQueue();
        }
      };

      processObj.exited.connect(function (exitCode) {
        // StdioCollector buffers are finalized before the fork emits exited.
        settle(exitCode, false);
      });
      processObj.runningChanged.connect(function () {
        // Process emits runningChanged, but not exited, on FailedToStart.
        if (!processObj.running)
          settle(-1, true);
      });

      processObj.running = true;
    } catch (e) {
      Logger.e("ImageCache", "Failed to create " + request.name + ":", e);
      runningUtilityProcesses--;
      try {
        request.onError(e);
      } finally {
        processUtilityQueue();
      }
    }
  }

  function getMtime(filePath, callback) {
    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["stat", "-c", "%Y", ${JSON.stringify(filePath)}]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    queueUtilityProcess({
                          name: "MtimeProcess",
                          processString: processString,
                          onComplete: function (exitCode, proc) {
                            const mtime = exitCode === 0 ? proc.stdout.trim() : "";
                            callback(mtime);
                          },
                          onError: function () {
                            callback("");
                          }
                        });
  }

  function checkFileExists(filePath, callback) {
    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["test", "-f", ${JSON.stringify(filePath)}]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    queueUtilityProcess({
                          name: "FileExistsProcess",
                          processString: processString,
                          onComplete: function (exitCode) {
                            callback(exitCode === 0);
                          },
                          onError: function () {
                            callback(false);
                          }
                        });
  }

  function getImageDimensions(filePath, callback) {
    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["identify", "-ping", "-format", "%w %h", ${JSON.stringify(filePath + "[0]")}]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    queueUtilityProcess({
                          name: "IdentifyProcess",
                          processString: processString,
                          onComplete: function (exitCode, proc) {
                            let width = 0, height = 0;
                            if (exitCode === 0) {
                              const parts = proc.stdout.trim().split(" ");
                              if (parts.length >= 2) {
                                width = parseInt(parts[0], 10) || 0;
                                height = parseInt(parts[1], 10) || 0;
                              }
                            }
                            callback(width, height);
                          },
                          onError: function () {
                            callback(0, 0);
                          }
                        });
  }

  // -------------------------------------------------
  // Cache Invalidation
  // -------------------------------------------------
  function invalidateThumbnail(sourcePath) {
    Logger.i("ImageCache", "Invalidating thumbnail for:", sourcePath);
    // Since cache keys include hash, we'd need to track mappings
    // For simplicity, clear all thumbnails
    clearThumbnails();
  }

  function invalidateLarge(sourcePath) {
    Logger.i("ImageCache", "Invalidating large for:", sourcePath);
    clearLarge();
  }

  function invalidateNotification(imageId) {
    // Same gate as every other notification cache removal: an image id is
    // sha256 of the notification source, so several rows can render one file.
    releaseNotificationImage(notificationsDir + imageId + ".png");
  }

  // -------------------------------------------------
  // Notification cache lifecycle
  // -------------------------------------------------
  // History rows persist `file://` URIs, callers pass plain paths, and both
  // forms address the same file with or without repeated slashes.
  function notificationPath(path) {
    if (!path)
      return "";
    return String(path).replace(/^file:\/\//, "").replace(/\/{2,}/g, "/");
  }

  // notificationsDir/<key>.png (or its temp artifact <key>.tmp-<key>.png) ->
  // <key>, the index pendingRequests uses.
  function notificationKeyForPath(path) {
    const dir = notificationPath(notificationsDir);
    const normalized = notificationPath(path);
    if (!normalized.startsWith(dir))
      return "";
    const name = normalized.substring(dir.length);
    const dot = name.indexOf(".");
    return dot > 0 ? name.substring(0, dot) : name;
  }

  // True while a notification cache artifact has to stay on disk: a request for
  // its key is in flight (writing its temp artifact, or about to hand the final
  // path to the row that asked) or the row owner says a consumer still renders
  // it. An owner that is absent or throws keeps the file: an orphan PNG is
  // cheaper than a history row or a live bubble pointing at a deleted image.
  function notificationCacheRetained(path) {
    const key = notificationKeyForPath(path);
    if (key && pendingRequests[key])
      return true;
    if (!notificationCacheInUse)
      return true;
    try {
      return notificationCacheInUse(path) !== false;
    } catch (e) {
      return true;
    }
  }

  // The ONLY place that unlinks a file in notificationsDir. invalidateNotification,
  // clearNotifications, NotificationService's stale sweep and its history/popup
  // releases all go through here, so one decision keeps a still-referenced PNG.
  // An unlink is serialized per path: the marker is registered before the `rm`
  // child is spawned and a request for the same path waits for it afterwards, so
  // a removal cannot race a new consumer into a dangling path. Returns true when
  // an unlink was started.
  function releaseNotificationImage(filePath) {
    const path = notificationPath(filePath);
    if (!path || !path.startsWith(notificationPath(notificationsDir)))
      return false;
    if (notificationCacheRetained(path) || notificationUnlinking[path])
      return false;

    const pending = {
      waiters: []
    };
    notificationUnlinking[path] = pending;

    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["rm", "-f", "--", ${JSON.stringify(path)}]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    queueUtilityProcess({
                          name: "UnlinkNotificationCache",
                          processString: processString,
                          onComplete: function () {
                            finishNotificationUnlink(path, pending);
                          },
                          onError: function () {
                            finishNotificationUnlink(path, pending);
                          }
                        });
    return true;
  }

  // The unlink process is done: release the marker and let the requests that
  // arrived meanwhile re-check (a rebuilt PNG is a hit, a removed one misses).
  function finishNotificationUnlink(path, pending) {
    if (notificationUnlinking[path] === pending)
      delete notificationUnlinking[path];
    const waiters = pending.waiters;
    pending.waiters = [];
    for (const entry of waiters)
      resumeRequest(entry);
  }

  function invalidateAvatar(username) {
    const usernameKey = Checksum.sha256(username);
    // URLs are part of the cache key, so remove every variant for this user,
    // including the legacy username-only filename and download temp files.
    Quickshell.execDetached(["find", contributorsDir, "-type", "f", "-name", usernameKey + "_*", "-delete"]);
  }

  // -------------------------------------------------
  // Clear Cache Functions
  // -------------------------------------------------
  function clearAll() {
    Logger.i("ImageCache", "Clearing all cache");
    clearThumbnails();
    clearLarge();
    clearBlurred();
    clearNotifications();
    clearContributors();
  }

  function clearThumbnails() {
    Logger.i("ImageCache", "Clearing thumbnails cache");
    Quickshell.execDetached(["rm", "-rf", wpThumbDir]);
    Quickshell.execDetached(["mkdir", "-p", wpThumbDir]);
  }

  function clearLarge() {
    Logger.i("ImageCache", "Clearing large cache");
    Quickshell.execDetached(["rm", "-rf", wpLargeDir]);
    Quickshell.execDetached(["mkdir", "-p", wpLargeDir]);
  }

  function clearBlurred() {
    Logger.i("ImageCache", "Clearing blurred wallpaper cache");
    Quickshell.execDetached(["rm", "-rf", wpBlurredDir]);
    Quickshell.execDetached(["mkdir", "-p", wpBlurredDir]);
  }

  function clearNotifications() {
    Logger.i("ImageCache", "Clearing notifications cache");
    // Every file this wipes goes through releaseNotificationImage, the single
    // gate that unlinks a notification PNG: history rows, live popups and
    // in-flight requests keep their file, everything else is removed.
    const processString = `
      import QtQuick
      import Quickshell.Io
      Process {
        command: ["find", ${JSON.stringify(notificationsDir)}, "-mindepth", "1", "-maxdepth", "1", "-type", "f"]
        stdout: StdioCollector { waitForEnd: true }
        stderr: StdioCollector { waitForEnd: true }
      }
    `;

    const processObject = Qt.createQmlObject(processString, root, "ClearNotificationsScan");
    processObject.exited.connect(function (exitCode) {
      if (exitCode === 0) {
        for (const path of processObject.stdout.text.split("\n"))
          root.releaseNotificationImage(path);
      }
      processObject.destroy();
    });
    processObject.running = true;
  }

  function clearContributors() {
    Logger.i("ImageCache", "Clearing contributors cache");
    Quickshell.execDetached(["rm", "-rf", contributorsDir]);
    Quickshell.execDetached(["mkdir", "-p", contributorsDir]);
  }

  // -------------------------------------------------
  // nosd-blur Detection (PATH, else the in-tree release binary)
  // -------------------------------------------------
  Process {
    id: checkBlurProcess
    command: ["sh", "-c", "command -v nosd-blur || { for b in release debug; do p=\"" + Quickshell.shellDir + "/tools/nosd-blur/target/\"$b\"/nosd-blur\"; [ -x \"$p\" ] && printf '%s' \"$p\" && exit 0; done; }"]
    running: false

    stdout: StdioCollector {}
    stderr: StdioCollector {}

    onExited: function (exitCode) {
      root.blurToolPath = stdout.text.trim();
      root.blurToolAvailable = (exitCode === 0 && root.blurToolPath !== "");
      if (root.blurToolAvailable) {
        Logger.i("ImageCache", "nosd-blur available:", root.blurToolPath);
      } else {
        Logger.w("ImageCache", "nosd-blur not found, live blur fallback will be used");
      }
    }
  }

  // -------------------------------------------------
  // ImageMagick Detection
  // -------------------------------------------------
  Process {
    id: checkMagickProcess
    // IM 7 renamed the CLI entry point to `magick`; IM 6 (which is what Guix
    // packages) only has `convert`/`identify`. Probing `magick` alone declared
    // ImageMagick missing on this host, which pushed every thumbnail onto the
    // Qt fallback path (a hidden PanelWindow doing grabToImage on the GUI
    // thread). Take whichever entry point exists and remember its name.
    command: ["sh", "-c", "if command -v magick >/dev/null 2>&1; then printf magick; elif command -v convert >/dev/null 2>&1; then printf convert; fi"]
    running: false

    stdout: StdioCollector {
      id: magickProbe
    }
    stderr: StdioCollector {}

    onExited: function (exitCode) {
      const bin = exitCode === 0 ? magickProbe.text.trim() : "";
      root.imageMagickBin = bin;
      root.imageMagickAvailable = bin !== "";
      root._imageMagickChecked = true;
      root.updateInitialized();
      if (root.imageMagickAvailable) {
        Logger.i("ImageCache", "ImageMagick available");
      } else {
        Logger.w("ImageCache", "ImageMagick not found, using Qt fallback");
      }
    }
  }
}
