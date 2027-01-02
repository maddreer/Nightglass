// Runs in YouTube Music's and Spotify's own pages when they show inside Nightglass: tells it what
// plays, and passes its buttons on. ADS is put in as true or false.
(() => {
    const host = location.hostname;
    const youtube = host === 'music.youtube.com', spotify = host === 'open.spotify.com';
    if (!(youtube || spotify) || window.top !== window || window.nightglass) return;

    // What the page does when a media key is pressed, and where it says it is.
    const does = {};
    let media = null, place = null;
    const session = navigator.mediaSession;
    if (session) {
        const on = session.setActionHandler.bind(session), at = session.setPositionState?.bind(session);
        session.setActionHandler = (name, act) => { does[name] = act; on(name, act); };
        if (at) session.setPositionState = state => { place = { ...state, since: performance.now() }; at(state); };
    }
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () {
        media = this;
        // YouTube's sound always goes through here; Spotify's only when there is a need for it.
        if (youtube || needed) route(this);
        return play.apply(this, arguments);
    };

    // The equalizer, the same ten bands as Nightglass's own, and what the visualizers see of the sound.
    const PITCHES = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
    const PLAIN = 'nightglass-plain', WEEK = 7 * 24 * 3600 * 1000;
    const routed = new WeakSet();
    let needed = false, sound = null, curve = '', heard = false, silent = 0;
    const plain = () => Date.now() - Number(localStorage.getItem(PLAIN) || 0) < WEEK;

    const build = () => {
        const context = new AudioContext({ latencyHint: 'playback' });
        const level = context.createGain();
        const bands = PITCHES.map(pitch => {
            const band = context.createBiquadFilter();
            band.type = 'peaking';
            band.frequency.value = pitch;
            band.Q.value = 1.41;
            return band;
        });
        const last = bands.reduce((from, band) => (from.connect(band), band), level);
        last.connect(context.destination);
        // Hands on what goes out, in small pieces; nothing comes out of it itself.
        const ear = context.createScriptProcessor(1024, 2, 2);
        ear.onaudioprocess = event => {
            const it = element();
            if (!it || it.paused) return;
            const [left, right] = [0, 1].map(i => event.inputBuffer.getChannelData(i));
            const whole = new Int16Array(left.length * 2);
            // As loud as the music is, however low it is turned.
            const gain = it.volume > 0 ? 32767 / Math.max(it.volume, 0.05) : 0;
            let any = false;
            for (let i = 0; i < left.length; i++) {
                any ||= left[i] !== 0 || right[i] !== 0;
                whole[2 * i] = Math.max(-32767, Math.min(32767, left[i] * gain));
                whole[2 * i + 1] = Math.max(-32767, Math.min(32767, right[i] * gain));
            }
            heard ||= any;
            window.ipc?.postMessage(`s${context.sampleRate},${btoa(String.fromCharCode(...new Uint8Array(whole.buffer)))}`);
        };
        last.connect(ear);
        ear.connect(context.destination);
        return { context, level, bands };
    };

    const shape = () => {
        if (!sound || !curve) return;
        const [level, ...gains] = curve.split(' ').map(Number);
        const now = sound.context.currentTime;
        sound.level.gain.setTargetAtTime(level, now, 0.03);
        gains.forEach((gain, i) => sound.bands[i].gain.setTargetAtTime(gain, now, 0.03));
    };

    const route = it => {
        if (!it || plain()) return;
        try {
            if (!sound) { sound = build(); shape(); }
            sound.context.resume();
            if (!routed.has(it)) {
                sound.context.createMediaElementSource(it).connect(sound.level);
                routed.add(it);
            }
        } catch { /* It plays as it would without this. */ }
    };

    // Protected music may come out of it as silence. Then the page starts over without it.
    setInterval(() => {
        const it = element();
        const quiet = it && routed.has(it) && !heard && !it.paused && !it.muted && it.volume > 0 && it.readyState > 2 && !advert();
        silent = quiet ? silent + 1 : 0;
        if (silent < 8) return;
        localStorage.setItem(PLAIN, Date.now());
        location.reload();
    }, 1000);

    const one = query => document.querySelector(query);
    const player = () => youtube ? one('#movie_player') : null;
    const element = () => (youtube && one('video')) || media;
    const advert = () => !!player()?.classList.contains('ad-showing');
    // The buttons of YouTube's player that can be on or off: the first shuffles, the last repeats.
    const pressed = () => [...document.querySelectorAll('ytmusic-wiz-player-controls button[aria-pressed]')].slice(0, 2);
    const shuffle = () => youtube ? pressed()[0] : one('[data-testid="control-button-shuffle"]');
    const repeat = () => youtube ? pressed()[1] : one('[data-testid="control-button-repeat"]');
    const state = button => button && (button.getAttribute('aria-pressed') || button.getAttribute('aria-checked'));

    const tell = () => {
        const about = session?.metadata, it = element();
        if (youtube && it && !it.paused && !routed.has(it)) route(it);
        let now = null;
        if (about?.title && it) {
            const art = [...(about.artwork || [])].sort((a, b) => parseInt(b.sizes) - parseInt(a.sizes))[0];
            const playing = !it.paused && !it.ended;
            let position = it.currentTime || 0, length = Number.isFinite(it.duration) ? it.duration : 0;
            if (spotify && place?.duration) {
                length = place.duration;
                position = (place.position || 0) + (playing ? (performance.now() - place.since) / 1000 : 0);
            }
            now = {
                title: about.title, artist: about.artist || '', album: about.album || '', art: art?.src || '',
                playing, position, length, ad: advert(), shuffle: state(shuffle()) ?? null, repeat: state(repeat()) ?? null,
                volume: player()?.getVolume?.() ?? null, seek: !!(does.seekto || youtube),
                curve, plain: plain(),
            };
        }
        window.ipc?.postMessage(JSON.stringify(now));
        return now;
    };

    window.nightglass = {
        tell,
        do(what, to) {
            const it = element(), me = player();
            switch (what) {
                case 'toggle': if (!it) break; if (it.paused) this.do('play'); else this.do('pause'); break;
                case 'play': does.play ? does.play({ action: 'play' }) : it?.play(); break;
                case 'pause': does.pause ? does.pause({ action: 'pause' }) : it?.pause(); break;
                case 'next': does.nexttrack ? does.nexttrack({ action: 'nexttrack' }) : one('[data-testid="control-button-skip-forward"]')?.click(); break;
                case 'prev': does.previoustrack ? does.previoustrack({ action: 'previoustrack' }) : one('[data-testid="control-button-skip-back"]')?.click(); break;
                case 'seek': if (advert()) break; me?.seekTo ? me.seekTo(to, true) : does.seekto?.({ action: 'seekto', seekTime: to }); break;
                case 'shuffle': shuffle()?.click(); break;
                case 'repeat': repeat()?.click(); break;
                case 'curve':
                    curve = to;
                    if (to.split(' ').slice(1).some(Number)) { needed = true; route(it); }
                    shape();
                    return;
                case 'route': needed = true; route(it); return;
                case 'volume': me?.unMute?.(); me?.setVolume?.(to); break;
            }
            setTimeout(tell, 120);
        },
    };
    setInterval(tell, 250);

    // A playlist opened from the sidebar plays right away. YouTube's addresses do that by themselves.
    if (spotify && location.hash === '#play') {
        let tries = 0;
        const start = setInterval(() => {
            const button = one('main [data-testid="action-bar-row"] [data-testid="play-button"]');
            button?.click();
            if (button || ++tries > 60) clearInterval(start);
        }, 250);
    }

    if (!(ADS && youtube)) return;
    // The ad blocker. What the player is told to play comes with a list of the ads to put before it:
    // without that list there are none.
    const LISTS = ['adPlacements', 'adSlots', 'playerAds', 'adBreakHeartbeatParams'];
    const clean = (it, deep = 2) => {
        if (!it || typeof it !== 'object') return it;
        for (const list of LISTS) if (list in it) delete it[list];
        if (deep) for (const inner of [it.playerResponse, it.response]) clean(inner, deep - 1);
        if (deep && Array.isArray(it)) for (const inner of it) clean(inner, deep - 1);
        return it;
    };
    const parse = JSON.parse;
    JSON.parse = function () { return clean(parse.apply(this, arguments)); };
    const json = Response.prototype.json;
    Response.prototype.json = async function () { return clean(await json.apply(this, arguments)); };
    // One that got through anyway is over at once.
    let hushed = false;
    setInterval(() => {
        const it = one('video');
        if (!it) return;
        if (advert()) {
            if (!hushed) { hushed = true; it.muted = true; }
            if (Number.isFinite(it.duration) && it.currentTime < it.duration - 0.2) it.currentTime = it.duration - 0.1;
            one('.ytp-ad-skip-button-modern, .ytp-skip-ad-button, .ytp-ad-skip-button')?.click();
        } else if (hushed) {
            hushed = false;
            it.muted = !!player()?.isMuted?.();
        }
    }, 150);
})();
