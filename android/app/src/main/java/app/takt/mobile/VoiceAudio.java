package app.takt.mobile;

import android.annotation.SuppressLint;
import android.media.AudioAttributes;
import android.media.AudioDeviceCallback;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.AudioTrack;
import android.media.MediaRecorder;
import android.media.audiofx.AcousticEchoCanceler;
import android.media.audiofx.NoiseSuppressor;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;

/** One media worker; no global volume changes, files or background recorder. */
final class VoiceAudio implements VoiceSession.Devices {
    // Process-local lease prevents delayed cleanup of one call from overriding the next.
    private static VoiceAudio owner;
    private static final Object ROUTE_LEASE=new Object();
    private final AudioManager manager;
    private AudioRecord rec;private AcousticEchoCanceler echo;private NoiseSuppressor noise;private AudioTrack track;
    private final int rate;
    private int captureRate,captureFill,verifiedInput;
    private short[] raw;
    private final short[] silence;
    private String inputKey="",outputKey="",inputActual="Не используется",outputActual="Нет звука";
    private String inputProblem="",outputProblem="";
    private boolean modeOwned,communicationOwned,outputBlocked,routeMonitor,routeReady;
    private volatile boolean devicesChanged=true;
    private long lastDevices,captureStarted,playStarted,communicationSince;
    private AndroidVoiceDevices inputs,outputs;
    private VoiceRoute.Device inSelected,outSelected;
    private final AudioDeviceCallback callback=new AudioDeviceCallback(){
        @Override public void onAudioDevicesAdded(AudioDeviceInfo[] list){devicesChanged=true;}
        @Override public void onAudioDevicesRemoved(AudioDeviceInfo[] list){devicesChanged=true;}
    };
    private static final int PCM=AudioFormat.ENCODING_PCM_16BIT;
    private static final int IN=AudioFormat.CHANNEL_IN_MONO, OUT=AudioFormat.CHANNEL_OUT_MONO;
    VoiceAudio(AudioManager manager){this(manager,1);}
    VoiceAudio(AudioManager manager,int version){this.manager=manager;rate=VoiceWire.rate(version);silence=new short[VoiceWire.samples(version)];}
    private static long now(){return java.util.concurrent.TimeUnit.NANOSECONDS.toMillis(System.nanoTime());}
    private static AudioFormat format(int rate,int mask){
        return new AudioFormat.Builder().setSampleRate(rate).setChannelMask(mask).setEncoding(PCM).build();
    }
    private boolean claim(){
        synchronized(ROUTE_LEASE){
            if(owner==this)return true;
            if(owner!=null)return false;
            owner=this;
            try{
                if(manager.getMode()==AudioManager.MODE_NORMAL){
                    manager.setMode(AudioManager.MODE_IN_COMMUNICATION);modeOwned=true;
                }
                manager.registerAudioDeviceCallback(callback,new Handler(Looper.getMainLooper()));routeMonitor=true;
            }catch(RuntimeException denied){/* preferred per-stream routing can still work */}
            return true;
        }
    }
    @Override public void selectRoutes(String in,String out){
        stopCapture();stopPlayback();
        inputKey=in;outputKey=out;
        inputProblem=outputProblem="";outputBlocked=false;devicesChanged=true;routeReady=false;
        // Clear only our previous communication selection, not another application's route.
        synchronized(ROUTE_LEASE){
            if(owner==this && communicationOwned && Build.VERSION.SDK_INT>=31){
                try{manager.clearCommunicationDevice();}catch(RuntimeException ignored){}
                communicationOwned=false;
            }
        }
    }
    @Override public boolean maintainRoutes(){
        if(!claim())return false;
        if(!devicesChanged && now()-lastDevices<1000)return false;
        devicesChanged=false;lastDevices=now();
        boolean changed=false;
        VoiceRoute.Device oldInput=inSelected,oldOutput=outSelected;
        inputs=AndroidVoiceDevices.enumerate(manager,true);outputs=AndroidVoiceDevices.enumerate(manager,false);
        inSelected=VoiceRoute.find(inputs.choices,inputKey);outSelected=VoiceRoute.find(outputs.choices,outputKey);
        if(!inputKey.isEmpty()&&inSelected==null){
            inputProblem="Микрофон недоступен. Выберите устройство.";
            if(rec!=null){stopCapture();changed=true;}
        }else if(oldInput!=null && (inSelected==null||oldInput.id!=inSelected.id)){
            if(rec!=null){stopCapture();changed=true;}
        }else if(rec==null&&!inputKey.isEmpty()&&inSelected!=null && !inputProblem.isEmpty()) {
            // A reconnect does not start the mic. The next explicit unmute can try again.
            inputProblem="";
        }
        if(!outputKey.isEmpty() && (outSelected==null || oldOutput!=null && oldOutput.id!=outSelected.id)){
            boolean was=outputBlocked;blockOutput("Вывод недоступен. Выберите доступное или системное устройство.");
            changed|=!was;
        }
        if(!routeReady && !outputBlocked){
            routeReady=true;
            if(!outputKey.isEmpty() && Build.VERSION.SDK_INT>=31){
                AudioDeviceInfo sink=outputs.communicationDevice(outSelected);
                try{
                    if(sink==null || !manager.setCommunicationDevice(sink)){
                        blockOutput("Android отклонил устройство вывода.");changed=true;
                    }else {communicationOwned=true;communicationSince=now();}
                }catch(RuntimeException denied){blockOutput("Android отклонил устройство вывода.");changed=true;}
            }
        }
        if(Build.VERSION.SDK_INT>=31 && communicationOwned && !outputConfirmed() && now()-communicationSince>1500){
            blockOutput("Android не подтвердил маршрут звонка.");changed=true;
        }
        return changed;
    }
    private boolean outputConfirmed(){
        if(Build.VERSION.SDK_INT<31 || outputKey.isEmpty())return true;
        try{
            AudioDeviceInfo d=manager.getCommunicationDevice();
            return VoiceRoute.routeConfirmed(outputKey,outSelected,d==null?0:d.getId());
        }catch(RuntimeException denied){return false;}
    }
    private void blockOutput(String reason){
        outputBlocked=true;outputProblem=reason;stopPlayback();
        synchronized(ROUTE_LEASE){
            if(owner==this && communicationOwned && Build.VERSION.SDK_INT>=31){
                try{manager.clearCommunicationDevice();}catch(RuntimeException ignored){}
                communicationOwned=false;
            }
        }
    }
    @Override public VoiceRoute.Snapshot routeSnapshot(){
        return new VoiceRoute.Snapshot(inputActual,outputActual,inputProblem+(inputProblem.isEmpty()||outputProblem.isEmpty()?"":" · ")+outputProblem);
    }
    @SuppressLint("MissingPermission")
    private void startCapture(){
        if(!inputKey.isEmpty() && inSelected==null)throw new IllegalStateException("input unavailable");
        if(outputBlocked && !outputKey.isEmpty())throw new IllegalStateException("paired route unavailable");
        inputProblem="";
        for(int hz:rate==16000?new int[]{16000,48000,32000}:new int[]{8000,16000,48000}){
            int min=AudioRecord.getMinBufferSize(hz,IN,PCM);if(min<=0||min>hz)continue;
            try{
                rec=new AudioRecord.Builder().setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
                     .setAudioFormat(format(hz,IN)).setBufferSizeInBytes(Math.max(min,hz*2*3/25)).build();
                if(rec.getState()!=AudioRecord.STATE_INITIALIZED)throw new IllegalStateException();
                if(inSelected!=null && !rec.setPreferredDevice(inputs.nativeDevice(inSelected))){
                    inputProblem="Android отклонил микрофон.";throw new IllegalStateException();
                }
                if(AcousticEchoCanceler.isAvailable()){
                    try{echo=AcousticEchoCanceler.create(rec.getAudioSessionId());if(echo!=null)echo.setEnabled(true);}
                    catch(RuntimeException ignored){}
                }
                if(NoiseSuppressor.isAvailable()){
                    try{noise=NoiseSuppressor.create(rec.getAudioSessionId());if(noise!=null)noise.setEnabled(true);}
                    catch(RuntimeException ignored){}
                }
                rec.startRecording();
                if(rec.getRecordingState()!=AudioRecord.RECORDSTATE_RECORDING)throw new IllegalStateException();
                captureRate=rec.getSampleRate();if(captureRate<rate||captureRate%rate!=0||captureRate>48000)throw new IllegalStateException("capture rate");captureFill=0;raw=new short[captureRate/25];verifiedInput=0;captureStarted=now();return;
            }catch(SecurityException denied){stopCapture();throw denied;}
             catch(RuntimeException unavailable){stopCapture();if(!inputProblem.isEmpty())break;}
        }
        if(inputProblem.isEmpty())inputProblem="Не удалось открыть микрофон.";
        throw new IllegalStateException("capture unavailable");
    }
    @Override public boolean capture(short[] out){
        if(!claim())return false;
        if(outputBlocked&&!outputKey.isEmpty()){inputProblem="Вывод недоступен. Микрофон выключен.";stopCapture();throw new IllegalStateException();}
        if(!outputConfirmed()){
            // While the platform is pairing the selected sink, default microphone identity can change.
            if(rec!=null){inputProblem="Маршрут звонка изменился.";stopCapture();throw new IllegalStateException();}
            return false;
        }
        if(rec==null)startCapture();
        AudioDeviceInfo device=rec.getRoutedDevice();int id=device==null?0:device.getId();
        inputActual=AndroidVoiceDevices.actual(device);
        if(VoiceRoute.microphoneChanged(verifiedInput,id)){
            inputProblem="Маршрут микрофона изменился. Включите его заново.";stopCapture();throw new IllegalStateException();
        }
        boolean confirmed=id>0 && VoiceRoute.routeConfirmed(inputKey,inSelected,id);
        if(!confirmed){
            // Discard anything read on an unverified input. Never transmit during device routing.
            rec.read(raw,0,raw.length,AudioRecord.READ_NON_BLOCKING);java.util.Arrays.fill(raw,(short)0);captureFill=0;
            if(now()-captureStarted>1200){inputProblem="Android не подтвердил выбранный микрофон.";stopCapture();throw new IllegalStateException();}
            return false;
        }
        verifiedInput=id;
        int n=rec.read(raw,captureFill,raw.length-captureFill,AudioRecord.READ_NON_BLOCKING);
        if(n<0)throw new IllegalStateException("capture stopped");captureFill+=n;
        if(captureFill<raw.length)return false;
        // Recheck immediately before forwarding, including an unplug during the read.
        AudioDeviceInfo after=rec.getRoutedDevice();
        if(after==null||after.getId()!=verifiedInput){inputProblem="Маршрут микрофона изменился.";stopCapture();throw new IllegalStateException();}
        VoiceWire.downsample(raw,out);
        captureFill=0;return true;
    }
    @Override public void stopCapture(){
        if(rec!=null){try{rec.stop();}catch(RuntimeException ignored){}}
        if(echo!=null){try{echo.release();}catch(RuntimeException ignored){}echo=null;}
        if(noise!=null){try{noise.release();}catch(RuntimeException ignored){}noise=null;}
        if(rec!=null){try{rec.release();}catch(RuntimeException ignored){}rec=null;}
        if(raw!=null)java.util.Arrays.fill(raw,(short)0);
        captureFill=0;raw=null;verifiedInput=0;inputActual="Не используется";
    }
    @Override public void play(short[] out){
        if(!claim()||outputBlocked)return;
        if(track==null){
            int min=AudioTrack.getMinBufferSize(rate,OUT,PCM);
            if(min<=0||min>16384)throw new IllegalStateException("playback unavailable");
            track=new AudioTrack.Builder().setAudioAttributes(new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
                .setAudioFormat(format(rate,OUT)).setTransferMode(AudioTrack.MODE_STREAM)
                .setBufferSizeInBytes(Math.max(rate*4/25,min)).build();
            if(track.getState()!=AudioTrack.STATE_INITIALIZED)throw new IllegalStateException("playback unavailable");
            if(!outputKey.isEmpty() && (outSelected==null||!track.setPreferredDevice(outputs.nativeDevice(outSelected)))){
                blockOutput("Android отклонил вывод. Выберите другое устройство.");return;
            }
            track.play();playStarted=now();
        }
        AudioDeviceInfo actual=track.getRoutedDevice();int id=actual==null?0:actual.getId();outputActual=AndroidVoiceDevices.actual(actual);
        if(!VoiceRoute.routeConfirmed(outputKey,outSelected,id)){
            // Prime with silence while Android confirms routing; never send a voice frame to a different output.
            if(now()-playStarted>1200){blockOutput("Android не подтвердил вывод. Выберите устройство.");return;}
            track.write(silence,0,silence.length,AudioTrack.WRITE_NON_BLOCKING);return;
        }
        int wrote=track.write(out,0,out.length,AudioTrack.WRITE_NON_BLOCKING);
        if(wrote<0)throw new IllegalStateException("playback stopped");
    }
    @Override public void stopPlayback(){
        if(track!=null){
            try{track.pause();track.flush();}catch(RuntimeException ignored){}
            try{track.release();}catch(RuntimeException ignored){}track=null;
        }
        outputActual="Нет звука";
    }
    @Override public void close(){
        stopCapture();stopPlayback();
        synchronized(ROUTE_LEASE){
            if(owner!=this)return;
            if(routeMonitor)try{manager.unregisterAudioDeviceCallback(callback);}catch(RuntimeException ignored){}
            if(communicationOwned && Build.VERSION.SDK_INT>=31)try{manager.clearCommunicationDevice();}catch(RuntimeException ignored){}
            // MODE_NORMAL releases only our mode request. Do not reselect somebody else's previous device.
            if(modeOwned)try{manager.setMode(AudioManager.MODE_NORMAL);}catch(RuntimeException ignored){}
            routeMonitor=communicationOwned=modeOwned=false;owner=null;
        }
    }
}
