package app.takt.mobile;

import android.annotation.SuppressLint;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioRecord;
import android.media.AudioTrack;
import android.media.MediaRecorder;
import android.media.audiofx.AcousticEchoCanceler;

/** Accessed by one audio worker only; no service, recording file or route/volume override. */
final class VoiceAudio implements VoiceSession.Devices {
    private AudioRecord rec; private AcousticEchoCanceler echo;
    private AudioTrack track; private int captureRate, captureFill;
    private short[] raw;
    private static final int PCM=AudioFormat.ENCODING_PCM_16BIT;
    private static final int IN=AudioFormat.CHANNEL_IN_MONO, OUT=AudioFormat.CHANNEL_OUT_MONO;
    private static AudioFormat format(int rate,int mask) {
        return new AudioFormat.Builder().setSampleRate(rate).setChannelMask(mask).setEncoding(PCM).build();
    }
    // Only called on an explicit, permission-checked unmute after the server's roster ack.
    @SuppressLint("MissingPermission")
    private void startCapture() {
        for(int hz:new int[]{8000,16000,48000}) {
            int min=AudioRecord.getMinBufferSize(hz,IN,PCM);
            if(min<=0 || min>hz) continue;
            try {
                rec=new AudioRecord.Builder().setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
                      .setAudioFormat(format(hz,IN)).setBufferSizeInBytes(Math.max(min,hz*2*3/25)).build();
                if(rec.getState()!=AudioRecord.STATE_INITIALIZED) throw new IllegalStateException();
                if(AcousticEchoCanceler.isAvailable()) {
                    try{echo=AcousticEchoCanceler.create(rec.getAudioSessionId()); if(echo!=null) echo.setEnabled(true);}
                    catch(RuntimeException ignored){/* optional device feature */}
                }
                rec.startRecording();
                if(rec.getRecordingState()!=AudioRecord.RECORDSTATE_RECORDING) throw new IllegalStateException();
                captureRate=hz; captureFill=0; raw=new short[hz/25]; return;
            } catch(SecurityException e) { stopCapture(); throw e; }
              catch(RuntimeException e) { stopCapture(); }
        }
        throw new IllegalStateException("capture unavailable");
    }
    @Override public boolean capture(short[] out) {
        if(rec==null) startCapture();
        int n=rec.read(raw,captureFill,raw.length-captureFill,AudioRecord.READ_NON_BLOCKING);
        if(n<0) throw new IllegalStateException("capture stopped");
        captureFill+=n;
        if(captureFill<raw.length) return false;
        int step=captureRate/8000;
        for(int i=0;i<out.length;i++) {
            int sum=0; for(int k=0;k<step;k++) sum+=raw[i*step+k];
            out[i]=(short)(sum/step);
        }
        captureFill=0; return true;
    }
    @Override public void stopCapture(){
        if(rec!=null) { try{rec.stop();}catch(RuntimeException ignored){} }
        if(echo!=null) {try{echo.release();}catch(RuntimeException ignored){} echo=null;}
        if(rec!=null) {try{rec.release();}catch(RuntimeException ignored){} rec=null;}
        if(raw!=null) java.util.Arrays.fill(raw,(short)0);
        captureFill=0;raw=null;
    }
    @Override public void play(short[] out) {
        if(track==null){
            int min=AudioTrack.getMinBufferSize(8000,OUT,PCM);
            if(min<=0 || min>16384) throw new IllegalStateException("playback unavailable");
            track=new AudioTrack.Builder().setAudioAttributes(new AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
                    .setAudioFormat(format(8000,OUT)).setTransferMode(AudioTrack.MODE_STREAM)
                    .setBufferSizeInBytes(Math.max(1280,min)).build();
            if(track.getState()!=AudioTrack.STATE_INITIALIZED) throw new IllegalStateException("playback unavailable");
            track.play();
        }
        // A congested device drops late samples rather than replaying old conversation.
        int wrote=track.write(out,0,out.length,AudioTrack.WRITE_NON_BLOCKING);
        if(wrote<0) throw new IllegalStateException("playback stopped");
    }
    @Override public void stopPlayback() {
        if(track!=null) {
            try{track.pause();track.flush();}catch(RuntimeException ignored){}
            try{track.release();}catch(RuntimeException ignored){} track=null;
        }
    }
    @Override public void close() {stopCapture();stopPlayback();}
}
