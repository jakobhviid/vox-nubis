// The lab's browser peer: headless Chromium in Talk's own web client, joining a conversation's call with fake media
// (a sine tone as the microphone, Chromium's test pattern as the camera), and reporting what it received as one JSON
// document on stdout. Run by run.sh in the lab instance, on its network, so 127.0.0.1:<port> is Nextcloud, coturn and
// the signaling server.
//
//   node peer.mjs --url URL --user USER --token TOKEN [--seconds N] [--tone HZ | --audio FILE] [--video]
//                 [--relay any|udp|tcp] [--toggle-mute N] [--codecs vp9,vp8] [--share] [--window WxH]
//                 [--camera WxH@FPS | --no-camera] [--commands FILE] [--status FILE] [--screenshot FILE]
//
// The password comes from PEER_PASSWORD (the login), and PEER_APP_PASSWORD (the API calls, when set). --seconds 0
// stays until SIGTERM (at most --max-seconds, default 3600).
// --relay forces the TURN server (iceTransportPolicy relay), and udp or tcp keeps only TURN URLs of that transport.
// --toggle-mute N mutes and unmutes the microphone every N seconds (Talk's own button). Progress goes to stderr; with
// --status the current document is also written to FILE every second. The document's timeline has each connection's
// ICE state changes and ICE restarts (its own, and the other side's it answered), and audio.gaps the stretches of a
// second or more without an audio packet once audio came, so a network change on the other side can be timed.
//
// --codecs keeps the video codecs to those named, in that order (vp8, vp9, av1, h264): a connection's video
// transceiver gets them as its codec preferences, and an offer to the HPB asks for them (its message's videocodec, as
// the signaling server takes it). With the HPB only the connection it publishes on (the one it offers) is limited, so
// it still receives what the others publish. Without it the peer is Talk's web client as it is, which asks for none, so the HPB
// gives VP8. video.codecs and sent.videoCodecs say which codecs were received and sent.
//
// Screen sharing: getDisplayMedia answers a canvas (1280x720, 15 frames a second) saying "<user>'s screen", with a
// clock and a moving square. --share starts sharing once in the call, with Talk's own button; with --commands, the
// in-call loop reads FILE every second and runs what it says (share or unshare; hand or lower, which raise and lower
// the hand with Talk's own button; react and an emoji, which sends it from Talk's reactions menu), then deletes it.
// reactionsSent counts the reactions sent so, and reactionsSeen lists the emoji that floated over the page's call
// (its own and others', in order, by Talk's reaction emoji appearing in the page). screenShares counts
// the shares started, sharing says whether one is live, sent.screen whether it is sent, and video.streams lists the
// video streams coming in at 5 frames a second or more.
//
// Many peers on one machine: --window sets the browser's size (default 1280x800; a small one shows Talk's call
// without video tiles, so it decodes almost none), --camera gives the camera that size and frame rate, and
// --no-camera hides the camera from the page, which then captures and sends no video (Talk shows "Error while
// accessing camera").

import fs from 'node:fs';
import puppeteer from 'puppeteer-core';

const options = { seconds: 20, maxSeconds: 3600, tone: 440, video: false, relay: '', toggleMute: 0, codecs: [], share: false, window: [1280, 800], camera: null };
const argv = process.argv.slice(2);
for (let index = 0; index < argv.length; index++) {
  const flag = argv[index];
  const value = () => argv[++index];
  switch (flag) {
    case '--url': options.url = value().replace(/\/$/, ''); break;
    case '--user': options.user = value(); break;
    case '--token': options.token = value(); break;
    case '--seconds': options.seconds = Number(value()); break;
    case '--max-seconds': options.maxSeconds = Number(value()); break;
    case '--tone': options.tone = Number(value()); break;
    case '--audio': options.audio = value(); break;
    case '--video': options.video = true; break;
    case '--relay': options.relay = value(); break;
    case '--toggle-mute': options.toggleMute = Number(value()); break;
    case '--codecs': options.codecs = value().toLowerCase().split(',').filter(Boolean); break;
    case '--share': options.share = true; break;
    case '--window': options.window = value().split('x').map(Number); break;
    case '--camera': options.camera = value().split(/[x@]/).map(Number); break;
    case '--no-camera': options.camera = 'none'; break;
    case '--commands': options.commands = value(); break;
    case '--status': options.status = value(); break;
    case '--screenshot': options.screenshot = value(); break;
    default: console.error(`unknown argument ${flag}`); process.exit(2);
  }
}
const password = process.env.PEER_PASSWORD;
if (!options.url || !options.user || !options.token || !password) {
  console.error('usage: PEER_PASSWORD=... node peer.mjs --url URL --user USER --token TOKEN [...]');
  process.exit(2);
}
if (options.codecs.some((codec) => !['vp8', 'vp9', 'av1', 'h264'].includes(codec))) {
  console.error('--codecs takes vp8, vp9, av1 and h264');
  process.exit(2);
}
if (options.window.length !== 2 || options.window.some((size) => !(size > 0))) {
  console.error('--window takes WIDTHxHEIGHT');
  process.exit(2);
}
if (options.camera === 'none' && options.video) {
  console.error('--no-camera and --video exclude each other');
  process.exit(2);
}
if (Array.isArray(options.camera) && (options.camera.length !== 3 || options.camera.some((size) => !(size > 0)))) {
  console.error('--camera takes WIDTHxHEIGHT@FPS');
  process.exit(2);
}
if (!['', 'any', 'udp', 'tcp'].includes(options.relay)) {
  console.error('--relay takes any, udp or tcp');
  process.exit(2);
}

const started = Date.now();
const log = (message) => console.error(`${((Date.now() - started) / 1000).toFixed(1).padStart(6)}s  ${options.user}: ${message}`);
let stopping = false;
process.on('SIGTERM', () => { log('SIGTERM: leaving'); stopping = true; });
process.on('SIGINT', () => { stopping = true; });

// A WAV file with a sine tone, which Chromium plays as the microphone (looped).
function toneFile(hertz) {
  const rate = 48000, seconds = 10, samples = rate * seconds;
  const buffer = Buffer.alloc(44 + samples * 2);
  buffer.write('RIFF', 0); buffer.writeUInt32LE(36 + samples * 2, 4); buffer.write('WAVE', 8);
  buffer.write('fmt ', 12); buffer.writeUInt32LE(16, 16); buffer.writeUInt16LE(1, 20); buffer.writeUInt16LE(1, 22);
  buffer.writeUInt32LE(rate, 24); buffer.writeUInt32LE(rate * 2, 28); buffer.writeUInt16LE(2, 32); buffer.writeUInt16LE(16, 34);
  buffer.write('data', 36); buffer.writeUInt32LE(samples * 2, 40);
  for (let sample = 0; sample < samples; sample++) {
    buffer.writeInt16LE(Math.round(Math.sin(2 * Math.PI * hertz * sample / rate) * 0.5 * 32767), 44 + sample * 2);
  }
  const path = `/tmp/tone-${hertz}.wav`;
  fs.writeFileSync(path, buffer);
  return path;
}

// The API calls (the call's participants, every second) take the app password when there is one: a login password is
// hashed again on each request, which costs Nextcloud more than a call full of peers can spare.
const auth = 'Basic ' + Buffer.from(`${options.user}:${process.env.PEER_APP_PASSWORD || password}`).toString('base64');
async function ocs(path) {
  const response = await fetch(`${options.url}/ocs/v2.php${path}`, {
    headers: { 'OCS-APIRequest': 'true', Accept: 'application/json', Authorization: auth },
  });
  if (!response.ok) throw new Error(`${path}: HTTP ${response.status}`);
  return (await response.json()).ocs.data;
}

const report = {
  user: options.user,
  token: options.token,
  url: options.url,
  state: 'starting',
  signalingMode: null,
  signalingServer: null,
  joined: false,
  joinedAfterSeconds: null,
  inCallSeconds: 0,
  callPeers: [],
  peersSeen: [],
  relay: options.relay || null,
  media: { audio: options.audio ? 'file' : `tone ${options.tone} Hz`, video: options.video, codecs: options.codecs },
  iceServers: [],
  peerConnections: [],
  audio: { received: false, packets: 0, bytes: 0, level: 0, recentLevel: 0, liveLevel: 0, energy: 0, frequencyHz: null },
  video: { received: false, packets: 0, bytes: 0, framesDecoded: 0, maxFramesPerSecond: 0, width: null, height: null, codecs: [], streams: [] },
  sent: { audio: false, video: false, screen: false, audioPackets: 0, videoPackets: 0, audioBytes: 0, videoBytes: 0, videoCodecs: [] },
  muteToggles: 0,
  screenShares: 0,
  hand: false,
  reactionsSent: 0,
  reactionsSeen: [],
  sharing: false,
  dataChannel: { received: {} },
  remoteState: {},
  timeline: [],
  errors: [],
};
function writeStatus() {
  if (options.status) {
    fs.writeFileSync(options.status + '.tmp', JSON.stringify(report, null, 1));
    fs.renameSync(options.status + '.tmp', options.status);
  }
}

// In the page, before Talk's scripts: a screen to share, the camera as --camera or --no-camera ask, keep every
// RTCPeerConnection, apply --relay and --codecs, and analyse remote audio.
function pageHook(relay, codecs, hpb, user, camera) {
  const Original = window.RTCPeerConnection;
  window.__vox = { connections: [], iceServers: [], analysers: new Map(), context: null, events: [], screens: [], screenShares: 0 };

  // A screen to share: headless Chromium has none, so getDisplayMedia answers a canvas's stream (1280x720, 15 frames
  // a second) that says whose screen it is, with a clock and a moving square, so a picture of it is plain to see.
  if (navigator.mediaDevices) {
    navigator.mediaDevices.getDisplayMedia = async () => {
      const canvas = document.createElement('canvas');
      canvas.width = 1280; canvas.height = 720;
      const context = canvas.getContext('2d');
      const begun = Date.now();
      const draw = () => {
        const seconds = (Date.now() - begun) / 1000;
        context.fillStyle = '#14213d';
        context.fillRect(0, 0, 1280, 720);
        context.fillStyle = '#fca311';
        const x = 80 + (Math.sin(seconds) + 1) / 2 * 1040;
        context.fillRect(x, 560, 80, 80);
        context.fillStyle = '#ffffff';
        context.textAlign = 'center';
        context.textBaseline = 'middle';
        context.font = 'bold 120px sans-serif';
        context.fillText(`${user}'s screen`, 640, 250, 1200);
        context.font = 'bold 72px monospace';
        context.fillText(new Date().toISOString().slice(11, 19), 640, 430);
      };
      draw();
      const stream = canvas.captureStream(15);
      const timer = setInterval(draw, 1000 / 15);
      const [track] = stream.getVideoTracks();
      const stop = track.stop.bind(track);
      track.stop = () => { clearInterval(timer); stop(); };
      window.__vox.screens.push(track);
      window.__vox.screenShares += 1;
      window.__vox.events.push([Date.now(), 'screen shared']);
      return stream;
    };
  }
  // --camera: the camera at that size and frame rate, whatever Talk asks for. --no-camera: no camera at all, so the
  // page captures and sends no video (a camera turned off still captures, and sends black frames).
  if (camera && navigator.mediaDevices) {
    const getUserMedia = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    const enumerateDevices = navigator.mediaDevices.enumerateDevices.bind(navigator.mediaDevices);
    if (camera === 'none') {
      navigator.mediaDevices.enumerateDevices = async () => (await enumerateDevices()).filter((device) => device.kind !== 'videoinput');
    }
    navigator.mediaDevices.getUserMedia = (constraints = {}) => {
      if (camera === 'none' && constraints.video) {
        if (!constraints.audio) return Promise.reject(new DOMException('Requested device not found', 'NotFoundError'));
        constraints = { ...constraints, video: false };
      } else if (constraints.video) {
        const [width, height, frameRate] = camera;
        constraints = { ...constraints, video: { ...(typeof constraints.video === 'object' ? constraints.video : {}), width: { exact: width }, height: { exact: height }, frameRate: { exact: frameRate } } };
      }
      return getUserMedia(constraints);
    };
  }
  window.__voxSharing = () => window.__vox.screens.some((track) => track.readyState === 'live');
  class Hooked extends Original {
    constructor(config = {}, ...rest) {
      config = { ...config };
      if (relay) {
        config.iceTransportPolicy = 'relay';
        if (relay === 'udp' || relay === 'tcp') {
          config.iceServers = (config.iceServers || []).map((server) => {
            const urls = [].concat(server.urls || server.url || []).filter((url) => url.startsWith('turn') && url.includes(`transport=${relay}`));
            return { ...server, urls };
          }).filter((server) => server.urls.length > 0);
        }
      }
      for (const server of config.iceServers || []) {
        for (const url of [].concat(server.urls || server.url || [])) {
          if (!window.__vox.iceServers.includes(url)) window.__vox.iceServers.push(url);
        }
      }
      super(config, ...rest);
      const index = window.__vox.connections.push(this) - 1;
      this.addEventListener('iceconnectionstatechange', () => window.__vox.events.push([Date.now(), `connection ${index}: ICE ${this.iceConnectionState}`]));
    }
    // Negotiation: each description set, local or remote, with its ICE username fragment (a new one is an ICE
    // restart), and offers made with iceRestart.
    createOffer(options, ...rest) {
      if (options && options.iceRestart) window.__vox.events.push([Date.now(), `connection ${window.__vox.connections.indexOf(this)}: ICE restart offer`]);
      this.__voxPrefer();
      return super.createOffer(options, ...rest);
    }
    createAnswer(...rest) {
      if (!hpb) this.__voxPrefer();
      return super.createAnswer(...rest);
    }
    // --codecs: each video transceiver's codecs, those named in their order, with the retransmission and error
    // correction entries kept.
    __voxPrefer() {
      if (!codecs.length) return;
      const available = (window.RTCRtpReceiver.getCapabilities('video') || { codecs: [] }).codecs;
      const name = (codec) => codec.mimeType.split('/')[1].toLowerCase();
      const chosen = codecs.flatMap((wanted) => available.filter((codec) => name(codec) === wanted));
      const helpers = available.filter((codec) => ['rtx', 'red', 'ulpfec', 'flexfec-03'].includes(name(codec)));
      for (const transceiver of this.getTransceivers()) {
        if (transceiver.receiver.track && transceiver.receiver.track.kind === 'video' && transceiver.setCodecPreferences) {
          try { transceiver.setCodecPreferences([...chosen, ...helpers]); } catch (error) { window.__vox.events.push([Date.now(), `codec preferences: ${error}`]); }
        }
      }
    }
    setLocalDescription(description, ...rest) {
      const result = super.setLocalDescription(description, ...rest);
      Promise.resolve(result).then(() => this.__voxNote('local', this.localDescription), () => {});
      return result;
    }
    setRemoteDescription(description, ...rest) {
      this.__voxNote('remote', description);
      return super.setRemoteDescription(description, ...rest);
    }
    __voxNote(side, description) {
      if (!description || !description.type) return;
      const ufrag = ((description.sdp || '').match(/a=ice-ufrag:(\S+)/) || [])[1];
      window.__vox.events.push([Date.now(), `connection ${window.__vox.connections.indexOf(this)}: ${side} ${description.type} (ufrag ${ufrag})`]);
    }
  }
  window.RTCPeerConnection = Hooked;
  window.webkitRTCPeerConnection = Hooked;

  // --codecs through the HPB: an offer sent to the signaling server (a publisher's) asks for the codecs, as Talk's
  // clients could with the server's offer-codecs feature.
  if (codecs.length) {
    const originalSend = window.WebSocket.prototype.send;
    window.WebSocket.prototype.send = function (data) {
      if (typeof data === 'string' && data.includes('"offer"')) {
        try {
          const message = JSON.parse(data);
          const inner = message.message && message.message.data;
          if (message.type === 'message' && inner && inner.type === 'offer') {
            inner.videocodec = codecs.join(',');
            data = JSON.stringify(message);
          }
        } catch { /* not ours */ }
      }
      return originalSend.call(this, data);
    };
  }

  // Every message received on a data channel, counted by its type (the status channel's audioOn, speaking, ...).
  window.__vox.dataChannel = {};
  const countMessages = (channel) => channel.addEventListener('message', (event) => {
    try {
      const type = JSON.parse(event.data).type;
      window.__vox.dataChannel[type] = (window.__vox.dataChannel[type] || 0) + 1;
    } catch { /* not JSON */ }
  });
  const originalCreate = Original.prototype.createDataChannel;
  Original.prototype.createDataChannel = function (...args) {
    const channel = originalCreate.apply(this, args);
    countMessages(channel);
    return channel;
  };
  const originalAdd = Original.prototype.addEventListener;
  Original.prototype.addEventListener = function (type, listener, ...rest) {
    if (type === 'datachannel' && !this.__voxCounting) {
      this.__voxCounting = true;
      originalAdd.call(this, 'datachannel', (event) => countMessages(event.channel));
    }
    return originalAdd.call(this, type, listener, ...rest);
  };

  // What Talk shows of each remote participant, sampled every 200 ms: muted (the tile's "Muted" indicator),
  // speaking (the name lit), camera (the video indicator); each state seen and how often it changed.
  window.__vox.remote = {};
  window.__voxWatch = () => {
    if (window.__vox.watching) return;
    window.__vox.watching = setInterval(() => {
      for (const tile of document.querySelectorAll('.video-container[id^="container_"][id$="_video_incoming"]')) {
        const peer = tile.id.slice('container_'.length, -'_video_incoming'.length);
        const now = {
          muted: !!tile.querySelector('.audioIndicator[title="Muted"]'),
          speaking: !!tile.querySelector('.participant-name--active') || tile.classList.contains('speaking'),
          video: !!tile.querySelector('.videoIndicator'),
        };
        const entry = window.__vox.remote[peer] || (window.__vox.remote[peer] = { now, seen: {}, changes: {} });
        for (const [key, value] of Object.entries(now)) {
          entry.seen[key] = [...new Set([...(entry.seen[key] || []), value])];
          if (entry.now[key] !== value) entry.changes[key] = (entry.changes[key] || 0) + 1;
        }
        entry.now = now;
      }
    }, 200);
  };

  // Level (RMS of the waveform, 0 to 1) and the strongest frequency of each remote audio track.
  window.__voxAnalyse = () => {
    const vox = window.__vox;
    for (const connection of vox.connections) {
      for (const receiver of connection.getReceivers()) {
        const track = receiver.track;
        if (!track || track.kind !== 'audio' || vox.analysers.has(track.id)) continue;
        vox.context = vox.context || new AudioContext();
        const source = vox.context.createMediaStreamSource(new MediaStream([track]));
        const analyser = vox.context.createAnalyser();
        analyser.fftSize = 8192;
        source.connect(analyser);
        vox.analysers.set(track.id, { analyser, level: 0, frequency: null });
      }
    }
    for (const entry of vox.analysers.values()) {
      const wave = new Float32Array(entry.analyser.fftSize);
      entry.analyser.getFloatTimeDomainData(wave);
      const level = Math.sqrt(wave.reduce((sum, value) => sum + value * value, 0) / wave.length);
      if (level > 0.01) {
        const spectrum = new Float32Array(entry.analyser.frequencyBinCount);
        entry.analyser.getFloatFrequencyData(spectrum);
        let peak = 0;
        for (let bin = 1; bin < spectrum.length; bin++) if (spectrum[bin] > spectrum[peak]) peak = bin;
        entry.frequency = Math.round(peak * vox.context.sampleRate / entry.analyser.fftSize);
      }
      entry.level = Math.max(entry.level, level);
      // The loudest over the last 3 s, for what is heard now (after a reconnection, say).
      entry.recent = (entry.recent || []).filter(([time]) => Date.now() - time < 3000);
      entry.recent.push([Date.now(), level]);
    }
    return [...vox.analysers.values()].map(({ level, frequency, recent }) => ({ level, frequency, recentLevel: Math.max(0, ...recent.map(([, value]) => value)) }));
  };

  // Every 250 ms, the audio packets received on all connections: the stretches without any, once audio came.
  window.__voxGaps = () => {
    if (window.__vox.gaps) return;
    const gaps = window.__vox.gaps = { list: [], last: null, packets: 0 };
    setInterval(async () => {
      let packets = 0;
      for (const connection of window.__vox.connections) {
        if (connection.connectionState === 'closed') continue;
        try {
          (await connection.getStats()).forEach((entry) => {
            if (entry.type === 'inbound-rtp' && entry.kind === 'audio') packets += entry.packetsReceived || 0;
          });
        } catch { /* gone */ }
      }
      const now = Date.now();
      // More packets, or a new connection's count: audio is coming.
      if (packets !== gaps.packets && packets > 0) {
        if (gaps.last !== null && now - gaps.last >= 1000) gaps.list.push([gaps.last, now]);
        gaps.last = now;
      }
      gaps.packets = packets;
    }, 250);
  };

  window.__voxStats = async () => {
    const result = [];
    window.__vox.last = window.__vox.last || new Map();
    for (const connection of window.__vox.connections) {
      // A closed connection has no stats left: it reports what it had last, so a peer that left still counts.
      if (connection.connectionState === 'closed' && window.__vox.last.has(connection)) {
        result.push({ ...window.__vox.last.get(connection), connectionState: 'closed', iceConnectionState: 'closed', sending: [] });
        continue;
      }
      const summary = {
        connectionState: connection.connectionState,
        iceConnectionState: connection.iceConnectionState,
        inbound: [], outbound: [], pair: null,
        // What this peer sends now: a live, enabled track (a muted microphone or a camera turned off is disabled).
        sending: connection.getSenders().filter((sender) => sender.track && sender.track.readyState === 'live' && sender.track.enabled)
          .map((sender) => (window.__vox.screens.includes(sender.track) ? 'screen' : sender.track.kind)),
      };
      try {
        const stats = await connection.getStats();
        const byId = new Map();
        stats.forEach((entry) => byId.set(entry.id, entry));
        stats.forEach((entry) => {
          if (entry.type === 'inbound-rtp') {
            summary.inbound.push({
              codec: (byId.get(entry.codecId) || {}).mimeType || null,
              kind: entry.kind, packets: entry.packetsReceived || 0, bytes: entry.bytesReceived || 0,
              audioLevel: entry.audioLevel || 0, energy: entry.totalAudioEnergy || 0,
              framesDecoded: entry.framesDecoded || 0, width: entry.frameWidth || null, height: entry.frameHeight || null,
              framesPerSecond: entry.framesPerSecond || 0,
            });
          } else if (entry.type === 'outbound-rtp') {
            summary.outbound.push({ kind: entry.kind, packets: entry.packetsSent || 0, bytes: entry.bytesSent || 0, codec: (byId.get(entry.codecId) || {}).mimeType || null });
          } else if (entry.type === 'transport' && entry.selectedCandidatePairId) {
            const pair = byId.get(entry.selectedCandidatePairId);
            const local = pair && byId.get(pair.localCandidateId);
            const remote = pair && byId.get(pair.remoteCandidateId);
            if (local && remote) {
              summary.pair = {
                local: `${local.candidateType}/${local.protocol}${local.relayProtocol ? ` (relay over ${local.relayProtocol})` : ''} ${local.address}:${local.port}`,
                remote: `${remote.candidateType}/${remote.protocol} ${remote.address}:${remote.port}`,
              };
            }
          }
        });
      } catch (error) {
        summary.error = String(error);
      }
      if (summary.inbound.length || summary.outbound.length) window.__vox.last.set(connection, summary);
      result.push(summary);
    }
    return result;
  };
}

// The first visible button whose text is one of the given labels, clicked; whether one was.
async function clickButton(page, labels, within = 'body', menus = false) {
  return page.evaluate((labels, within, menus) => {
    for (const root of document.querySelectorAll(within)) {
      for (const button of root.querySelectorAll(menus ? 'button, [role="menuitem"]' : 'button')) {
        const text = (button.innerText || button.getAttribute('aria-label') || '').trim();
        if (labels.some((label) => text === label || text.startsWith(label)) && button.getClientRects().length > 0 && !button.disabled) {
          button.click();
          return text;
        }
      }
    }
    return null;
  }, labels, within, menus);
}

const sleep = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));

// Two changes to what Talk's web client loads, through the DevTools protocol's Fetch domain:
// - It refuses to share a screen on a page loaded over plain HTTP (an error HTTPS_REQUIRED, before it asks the
//   browser), and the lab has no HTTPS. Its scripts arrive with that one comparison of the page's protocol with
//   "http:" made false.
// - The virtual background's segmentation model (WebAssembly, loaded more than once) and its pictures never load: a
//   peer has no use for them, and without them it needs less memory, which counts with many peers on one instance.
const HTTP_CHECK = '"http:"===window.location.protocol';
const BLOCKED = ['*/spreed/js/vision_wasm_internal*', '*.tflite*', '*/spreed/img/backgrounds/*'];
async function interceptTalk(page) {
  const session = await page.createCDPSession();
  session.on('Fetch.requestPaused', async ({ requestId, responseStatusCode, responseHeaders }) => {
    try {
      if (responseStatusCode === undefined) {
        await session.send('Fetch.failRequest', { requestId, errorReason: 'BlockedByClient' });
        return;
      }
      if (responseStatusCode === 200) {
        const { body, base64Encoded } = await session.send('Fetch.getResponseBody', { requestId });
        const text = base64Encoded ? Buffer.from(body, 'base64').toString('utf8') : body;
        if (text.includes(HTTP_CHECK)) {
          // The body comes decoded: its length and encoding headers no longer hold.
          const headers = (responseHeaders || []).filter(({ name }) => !/^content-(length|encoding)$/i.test(name));
          await session.send('Fetch.fulfillRequest', {
            requestId, responseCode: 200, responseHeaders: headers,
            body: Buffer.from(text.replaceAll(HTTP_CHECK, 'false')).toString('base64'),
          });
          return;
        }
      }
      await session.send('Fetch.continueRequest', { requestId });
    } catch (error) {
      report.errors.push(`intercepting Talk's files: ${error.message}`);
      await session.send('Fetch.continueRequest', { requestId }).catch(() => {});
    }
  });
  await session.send('Fetch.enable', {
    patterns: [
      ...BLOCKED.map((urlPattern) => ({ urlPattern, requestStage: 'Request' })),
      { urlPattern: '*/spreed/js/*', resourceType: 'Script', requestStage: 'Response' },
    ],
  });
}

// The visible buttons' and menu items' labels, for an error that says what the page offered instead.
async function labels(page) {
  return page.evaluate(() => [...document.querySelectorAll('button, [role="menuitem"]')]
    .filter((element) => element.getClientRects().length > 0)
    .map((element) => (element.getAttribute('aria-label') || element.innerText || '').trim()).filter(Boolean));
}

// Talk's labels, step by step. Its screen share button is "Enable screensharing", or "Screensharing options" while
// someone else shares (a click there starts sharing too); "Stop screensharing" is a button of its own or, while someone
// else shares, an entry in that menu. A menu entry after the share button is for a browser that asks which screen.
const SHARE_LABELS = [['Enable screensharing', 'Screensharing options'], ['Share whole screen', 'Share screen']];
const UNSHARE_LABELS = [['Screensharing options', 'Stop screensharing'], ['Stop screensharing']];

// Screen sharing with Talk's own controls, done once the page's screen track is live (or, to stop, ended).
async function setSharing(page, on) {
  if (await page.evaluate(() => window.__voxSharing()) === on) return true;
  const steps = on ? SHARE_LABELS : UNSHARE_LABELS;
  for (const step of steps) {
    const clicked = await clickButton(page, step, 'body', true);
    if (clicked) log(`clicked "${clicked}"`);
    await sleep(500);
    if (await page.evaluate(() => window.__voxSharing()) === on) return true;
  }
  for (let tries = 0; tries < 10; tries++) {
    if (await page.evaluate(() => window.__voxSharing()) === on) return true;
    await sleep(500);
  }
  report.errors.push(`${on ? 'share' : 'unshare'}: still ${on ? 'not ' : ''}sharing; the page offered: ${(await labels(page)).join(' | ')}`);
  return false;
}

// The hand with Talk's own control: "Raise hand (R)" or "Lower hand (R)", which Talk 25 puts at the top of the
// reactions' menu ("Send a reaction"); done once the menu offers the other one.
async function handOffered(page) {
  await clickButton(page, ['Send a reaction'], 'body', true);
  await sleep(500);
  const offered = (await labels(page)).filter((label) => /^(Raise|Lower) hand/.test(label));
  await page.keyboard.press('Escape');
  await sleep(300);
  return offered;
}

async function setHand(page, up) {
  const want = up ? 'Lower hand' : 'Raise hand';
  let offered = [];
  for (let tries = 0; tries < 3; tries++) {
    offered = await handOffered(page);
    if (offered.some((label) => label.startsWith(want))) break;
    await clickButton(page, ['Send a reaction'], 'body', true);
    await sleep(500);
    const clicked = await clickButton(page, [up ? 'Raise hand' : 'Lower hand'], 'body', true);
    if (clicked) log(`clicked "${clicked}"`);
    await page.keyboard.press('Escape');
    await sleep(700);
  }
  offered = await handOffered(page);
  report.hand = offered.some((label) => label.startsWith(want)) ? up : !up;
  if (report.hand !== up) report.errors.push(`${up ? 'hand' : 'lower'}: the reactions' menu offered: ${offered.join(' | ') || 'nothing about the hand'}`);
}

// A reaction from Talk's reactions menu ("Send a reaction"), by its emoji; counted once the menu took the click.
async function sendReaction(page, emoji) {
  await clickButton(page, ['Send a reaction'], 'body', true);
  await sleep(500);
  const clicked = await clickButton(page, [emoji], 'body', true);
  if (clicked) { report.reactionsSent += 1; log(`reacted ${emoji}`); } else report.errors.push(`react: the reactions' menu offered: ${(await labels(page)).join(' | ')}`);
  await page.keyboard.press('Escape');
  await sleep(300);
}

// Each of Talk's reaction emoji that appears in the page outside its menus: a reaction floating over the call, sent or
// received (Talk's toaster shows it as a picture whose alt is the emoji).
const SEEN_REACTIONS = ['❤️', '🎉', '👏', '👋', '👍', '👎', '🔥', '😂', '🤩', '🤔', '😲', '😥'];
async function watchReactions(page) {
  await page.evaluate((emoji) => {
    window.__voxReactions = [];
    new MutationObserver((mutations) => {
      for (const mutation of mutations) {
        for (const node of mutation.addedNodes) {
          const element = node.nodeType === 1 ? node : node.parentElement;
          if (!element || element.closest('[role="menu"], [role="dialog"], .popover, button')) continue;
          // Talk's toaster shows a reaction as a picture (alt the emoji), or as text where it has no picture.
          const elements = node.nodeType === 1 ? [node, ...node.querySelectorAll('*')] : [];
          const found = node.nodeType === 1
            ? elements.map((e) => (e.matches('img[alt]') ? e.alt : e.children.length ? '' : (e.textContent || '').trim()))
            : [(node.textContent || '').trim()];
          for (const text of found) if (emoji.includes(text)) window.__voxReactions.push(text);
        }
      }
    }).observe(document.body, { childList: true, subtree: true });
  }, SEEN_REACTIONS);
}

const frameHistory = [];
let bestFrameRate = 0;
async function summarise(page) {
  const connections = await page.evaluate(() => window.__voxStats());
  const analysed = await page.evaluate(() => window.__voxAnalyse());
  report.iceServers = await page.evaluate(() => window.__vox.iceServers);
  const audio = { received: false, packets: 0, bytes: 0, level: 0, recentLevel: 0, liveLevel: 0, energy: 0, frequencyHz: null };
  const video = { received: false, packets: 0, bytes: 0, framesDecoded: 0, width: null, height: null, codecs: [], streams: [] };
  const sent = { audio: false, video: false, screen: false, audioPackets: 0, videoPackets: 0, audioBytes: 0, videoBytes: 0, videoCodecs: [] };
  const noteCodec = (list, entry) => { if (entry.codec && entry.packets > 0 && !list.includes(entry.codec)) list.push(entry.codec); };
  for (const connection of connections) {
    if (connection.sending.includes('audio')) sent.audio = true;
    if (connection.sending.includes('video')) sent.video = true;
    if (connection.sending.includes('screen')) sent.screen = true;
    for (const inbound of connection.inbound) {
      if (inbound.kind === 'audio') {
        audio.packets += inbound.packets; audio.bytes += inbound.bytes; audio.energy += inbound.energy;
        audio.level = Math.max(audio.level, inbound.audioLevel);
        // The level getStats reports now, on connections still up: what is heard at this moment.
        if (connection.connectionState === 'connected') audio.liveLevel = Math.max(audio.liveLevel, inbound.audioLevel);
      } else if (inbound.kind === 'video') {
        video.packets += inbound.packets; video.bytes += inbound.bytes; video.framesDecoded += inbound.framesDecoded;
        noteCodec(video.codecs, inbound);
        if (inbound.width) { video.width = inbound.width; video.height = inbound.height; }
        // The video streams coming in now, each at 5 frames a second or more (a camera turned off sends about one).
        if (connection.connectionState === 'connected' && inbound.framesPerSecond >= 5) {
          video.streams.push({ width: inbound.width, height: inbound.height, framesPerSecond: inbound.framesPerSecond });
        }
      }
    }
    for (const outbound of connection.outbound) {
      if (outbound.kind === 'audio') { sent.audioPackets += outbound.packets; sent.audioBytes += outbound.bytes; }
      if (outbound.kind === 'video') { sent.videoPackets += outbound.packets; sent.videoBytes += outbound.bytes; noteCodec(sent.videoCodecs, outbound); }
    }
  }
  const loudest = analysed.filter((entry) => entry.frequency).sort((one, other) => other.level - one.level)[0];
  if (loudest) audio.frequencyHz = loudest.frequency;
  audio.level = Math.max(audio.level, ...analysed.map((entry) => entry.level), 0);
  audio.level = Math.round(audio.level * 1000) / 1000;
  audio.liveLevel = Math.round(audio.liveLevel * 1000) / 1000;
  audio.recentLevel = Math.round(Math.max(0, ...analysed.map((entry) => entry.recentLevel)) * 1000) / 1000;
  audio.energy = Math.round(audio.energy * 1000) / 1000;
  audio.received = audio.packets > 0 && audio.level > 0.01;
  // A camera turned off still sends black frames, about one a second: received means real video, the best frame rate
  // over 3 s at 5 or more.
  frameHistory.push([Date.now(), video.framesDecoded]);
  while (frameHistory.length > 1 && Date.now() - frameHistory[0][0] > 3000) frameHistory.shift();
  const [[firstTime, firstFrames]] = frameHistory;
  if (Date.now() - firstTime >= 2000) {
    bestFrameRate = Math.max(bestFrameRate, (video.framesDecoded - firstFrames) * 1000 / (Date.now() - firstTime));
  }
  video.maxFramesPerSecond = Math.round(bestFrameRate * 10) / 10;
  video.received = bestFrameRate >= 5;
  report.audio = audio;
  report.video = video;
  report.sent = sent;
  ({ screenShares: report.screenShares, sharing: report.sharing } = await page.evaluate(() => ({ screenShares: window.__vox.screenShares, sharing: window.__voxSharing() })));
  report.dataChannel = { received: await page.evaluate(() => window.__vox.dataChannel) };
  report.remoteState = await page.evaluate(() => window.__vox.remote);
  const since = (time) => Math.round((time - started) / 100) / 10;
  const { events, gaps } = await page.evaluate(() => ({ events: window.__vox.events, gaps: window.__vox.gaps }));
  report.timeline = events.map(([time, event]) => ({ t: since(time), event }));
  if (gaps) {
    audio.gaps = gaps.list.map(([from, to]) => ({ from: since(from), seconds: Math.round((to - from) / 100) / 10 }));
    // A gap still open counts too.
    if (gaps.last !== null && Date.now() - gaps.last >= 1000) audio.gaps.push({ from: since(gaps.last), seconds: Math.round((Date.now() - gaps.last) / 100) / 10, open: true });
    audio.longestGapSeconds = Math.max(0, ...audio.gaps.map((gap) => gap.seconds));
  }
  report.peerConnections = connections.map(({ connectionState, iceConnectionState, pair, inbound, outbound }) => ({
    connectionState, iceConnectionState,
    selectedPair: pair,
    receives: [...new Set(inbound.filter((entry) => entry.packets > 0).map((entry) => entry.kind))],
    sends: [...new Set(outbound.filter((entry) => entry.packets > 0).map((entry) => entry.kind))],
  }));
}

async function callPeers() {
  try {
    const participants = await ocs(`/apps/spreed/api/v4/call/${options.token}`);
    const me = participants.filter((participant) => participant.actorType === 'users' && participant.actorId === options.user);
    const others = participants.filter((participant) => !(participant.actorType === 'users' && participant.actorId === options.user));
    report.callPeers = [...new Set(others.map((participant) => participant.actorId))].sort();
    report.peersSeen = [...new Set([...report.peersSeen, ...report.callPeers])].sort();
    return me.length > 0;
  } catch (error) {
    return false;
  }
}

let browser;
let exitCode = 0;
try {
  try {
    const settings = await ocs(`/apps/spreed/api/v3/signaling/settings?token=${options.token}`);
    report.signalingMode = settings.signalingMode;
    report.signalingServer = settings.server || null;
  } catch (error) {
    report.errors.push(`signaling settings: ${error.message}`);
  }
  const audioFile = options.audio || toneFile(options.tone);
  browser = await puppeteer.launch({
    executablePath: process.env.CHROME || '/usr/bin/chromium',
    headless: true,
    // SIGTERM is the peer's to handle (leave the call, report), not puppeteer's (close the browser at once).
    handleSIGTERM: false,
    handleSIGINT: false,
    handleSIGHUP: false,
    args: [
      '--no-sandbox',
      '--disable-dev-shm-usage',
      '--disable-gpu',
      '--no-zygote',
      '--in-process-gpu',
      '--disable-features=AudioServiceOutOfProcess,SpareRendererForSitePerProcess',
      '--renderer-process-limit=1',
      `--window-size=${options.window.join(',')}`,
      '--use-fake-device-for-media-stream',
      '--use-fake-ui-for-media-stream',
      `--use-file-for-fake-audio-capture=${audioFile}`,
      '--autoplay-policy=no-user-gesture-required',
    ],
    defaultViewport: { width: options.window[0], height: options.window[1] },
  });
  // The tab the browser opened with, rather than a second one beside it.
  const [page] = await browser.pages();
  // Talk warns about a browser it does not know, and headless Chromium says it is HeadlessChrome.
  await page.setUserAgent((await browser.userAgent()).replace('HeadlessChrome', 'Chrome'));
  page.on('pageerror', (error) => report.errors.length < 20 && report.errors.push(`page: ${String(error.message).slice(0, 200)}`));
  await interceptTalk(page);
  await page.evaluateOnNewDocument(pageHook, options.relay === 'any' ? 'any' : options.relay, options.codecs, report.signalingMode === 'external', options.user, options.camera);

  report.state = 'logging-in';
  writeStatus();
  log(`logging in to ${options.url}`);
  await page.goto(`${options.url}/login`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#user', { timeout: 30000 });
  await page.type('#user', options.user);
  await page.type('#password', password);
  await Promise.all([
    page.waitForNavigation({ waitUntil: 'domcontentloaded', timeout: 60000 }),
    page.keyboard.press('Enter'),
  ]);
  if (page.url().includes('/login')) throw new Error('login failed');

  report.state = 'joining';
  writeStatus();
  log(`opening the conversation ${options.token}`);
  await page.goto(`${options.url}/call/${options.token}`, { waitUntil: 'domcontentloaded' });

  // Talk's own join: the top bar's "Join call" (or "Start call"), then its "Check devices" dialog when it shows. In
  // the call once the page shows "Leave call" and the API lists this user in it (the API alone could be a session an
  // earlier run left behind).
  const deadline = Date.now() + 60000;
  let clicked = null, clickedAt = 0, dialogLogged = false;
  while (!report.joined && Date.now() < deadline && !stopping) {
    const dialog = await page.evaluate(() => {
      const dialogs = [...document.querySelectorAll('[role="dialog"]')].filter((element) => element.getClientRects().length > 0);
      const found = dialogs.find((element) => [...element.querySelectorAll('button')]
        .some((button) => /^(Join call|Start call)/.test(button.innerText.trim())));
      if (!found) return null;
      found.setAttribute('data-vox-dialog', '1');
      return [...found.querySelectorAll('button')].map((button) => (button.getAttribute('aria-label') || button.innerText || '').trim()).filter(Boolean);
    });
    if (dialog) {
      if (!dialogLogged) { log(`device check dialog: ${dialog.join(' | ')}`); dialogLogged = true; }
      // The camera: on with --video, off without. Its toggle is labelled with what a click would do, and its key.
      const toggle = await clickButton(page, [options.video ? 'Enable video (V)' : 'Disable video (V)'], '[data-vox-dialog]');
      if (toggle) log(`dialog: clicked "${toggle}"`);
      const join = await clickButton(page, ['Join call', 'Start call'], '[data-vox-dialog]');
      if (join) { log(`dialog: clicked "${join}"`); clicked = join; clickedAt = Date.now(); }
    } else if (Date.now() - clickedAt > 10000) {
      const join = await clickButton(page, ['Join call', 'Start call']);
      if (join) { log(`clicked "${join}"`); clicked = join; clickedAt = Date.now(); }
    }
    await sleep(1000);
    const leaving = await page.evaluate(() => [...document.querySelectorAll('button')]
      .some((button) => button.getClientRects().length > 0 && /^(Leave call|End call)/.test((button.innerText || button.getAttribute('aria-label') || '').trim())));
    report.joined = leaving && await callPeers();
  }
  if (!report.joined) throw new Error(`did not join the call (last clicked: ${clicked})`);
  report.joinedAfterSeconds = Math.round((Date.now() - started) / 100) / 10;
  report.state = 'in-call';
  log(`joined after ${report.joinedAfterSeconds} s`);

  // The camera as asked, in case the dialog did not show. Only the local toggle has the key in its label: a remote
  // participant's tile has a "Disable video" of its own, which stops receiving their video.
  const toggled = await clickButton(page, [options.video ? 'Enable video (V)' : 'Disable video (V)']);
  if (toggled) log(`clicked "${toggled}"`);
  await page.evaluate(() => window.__voxWatch());
  await page.evaluate(() => window.__voxGaps());
  await watchReactions(page);
  if (options.share) await setSharing(page, true);

  const inCall = Date.now();
  const limit = (options.seconds > 0 ? options.seconds : options.maxSeconds) * 1000;
  let lastToggle = Date.now();
  while (Date.now() - inCall < limit && !stopping) {
    await sleep(1000);
    if (options.toggleMute > 0 && Date.now() - lastToggle >= options.toggleMute * 1000) {
      lastToggle = Date.now();
      const pressed = await clickButton(page, ['Mute audio', 'Unmute audio']);
      if (pressed) { report.muteToggles += 1; log(`clicked "${pressed}"`); }
    }
    // A command from run.sh (share, unshare), one per file.
    if (options.commands && fs.existsSync(options.commands)) {
      const command = fs.readFileSync(options.commands, 'utf8').trim();
      fs.rmSync(options.commands, { force: true });
      log(`command: ${command}`);
      if (command === 'share' || command === 'unshare') await setSharing(page, command === 'share');
      else if (command === 'hand' || command === 'lower') await setHand(page, command === 'hand');
      else if (command.startsWith('react ')) await sendReaction(page, command.slice('react '.length).trim());
      else report.errors.push(`unknown command ${command}`);
    }
    await summarise(page);
    report.reactionsSeen = await page.evaluate(() => window.__voxReactions || []);
    // The camera as asked once more, for a while: on a busy machine the devices can come after the join.
    if (Date.now() - inCall < 30000 && report.sent.video !== options.video) {
      const camera = await clickButton(page, [options.video ? 'Enable video (V)' : 'Disable video (V)']);
      if (camera) log(`clicked "${camera}"`);
    }
    await callPeers();
    report.inCallSeconds = Math.round((Date.now() - inCall) / 1000);
    writeStatus();
  }
  await summarise(page);
  await callPeers();
  if (options.screenshot) await page.screenshot({ path: options.screenshot });
  await clickButton(page, ['Leave call']);
  await sleep(1000);
  report.state = 'done';
} catch (error) {
  report.state = 'failed';
  report.errors.push(String(error.message || error));
  exitCode = 1;
  try {
    if (options.screenshot && browser) {
      const [page] = (await browser.pages()).slice(-1);
      await page.screenshot({ path: options.screenshot });
    }
  } catch { /* the screenshot is a bonus */ }
} finally {
  writeStatus();
  if (browser) await browser.close().catch(() => {});
}
process.stdout.write(JSON.stringify(report) + '\n');
process.exit(exitCode);
