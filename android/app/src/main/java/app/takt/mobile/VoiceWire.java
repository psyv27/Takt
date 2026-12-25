package app.takt.mobile;

import java.nio.ByteBuffer;
import java.util.ArrayDeque;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Fixed-width PCMU/40ms media. All clocks are monotonic; mixers are per call. */
final class VoiceWire {
    static final String SUB = "takt.voice.pcmu.v1", SUB_V2="takt.voice.pcmu16.v2";
    static int rate(int version){if(version==1)return 8000;if(version==2)return 16000;throw new IllegalArgumentException();}
    static int samples(int version){return rate(version)/25;}
    static String sub(int version){return rate(version)==16000?SUB_V2:SUB;}
    static String codec(int version){return rate(version)==16000?"pcmu16k40":"pcmu8k40";}
    static final int SAMPLES = 320, MAX_PEERS = 8;
    static final long MAX_ID = (1L << 53) - 1, U32 = 0xffffffffL;
    static final class Peer {
        final long id, stream; final String name; final boolean mic;
        Peer(long id,long stream,String name,boolean mic) {
            this.id=id; this.stream=stream; this.name=name; this.mic=mic;
        }
    }
    static long number(JSONObject j,String key,long min,long max) throws JSONException {
        Object v=j.get(key);
        if (!(v instanceof Integer || v instanceof Long)) throw new JSONException("number");
        long n=((Number)v).longValue();
        if(n<min || n>max) throw new JSONException("range");
        return n;
    }
    static List<Peer> roster(JSONObject j,long self,long stream) throws JSONException {
        JSONArray a=j.getJSONArray("participants");
        if(a.length()==0 || a.length()>MAX_PEERS) throw new JSONException("roster");
        java.util.ArrayList<Peer> out=new java.util.ArrayList<>(a.length());
        long prev=0; boolean own=false;
        for(int i=0;i<a.length();i++) {
            JSONObject x=a.getJSONObject(i);
            long id=number(x,"userId",1,MAX_ID), sid=number(x,"streamId",1,U32);
            Object name=x.get("username"), mic=x.get("mic");
            if(!(name instanceof String) || !((String)name).matches("[A-Za-z0-9_]{3,32}")
                    || !(mic instanceof Boolean) || id<=prev) throw new JSONException("participant");
            for(Peer p:out) if(p.stream==sid) throw new JSONException("stream");
            prev=id; if(id==self) own=sid==stream;
            out.add(new Peer(id,sid,(String)name,(Boolean)mic));
        }
        if(!own) throw new JSONException("self");
        return java.util.Collections.unmodifiableList(out);
    }
    static int encode(short pcm) {
        int x=pcm, mask=0xff;
        if(x<0) {mask=0x7f; x=-x;}
        x=Math.min(32635,x)+132;
        int exponent=24-Integer.numberOfLeadingZeros(x);
        return mask ^ ((exponent<<4) | ((x>>(exponent+3))&15));
    }
    static int decode(byte code) {
        int v=(~code)&255;
        int n=(((v&15)<<3)+132)<<((v>>4)&7);
        return (v&128)!=0 ? 132-n : n-132;
    }
    static byte[] tx(long seq,short[] pcm){return tx(seq,pcm,1);}
    static byte[] tx(long seq,short[] pcm,int version) {
        if(seq<0 || seq>U32 || pcm.length!=samples(version)) throw new IllegalArgumentException();
        ByteBuffer b=ByteBuffer.allocate(5+pcm.length).put((byte)1).putInt((int)seq);
        for(short v:pcm) b.put((byte)encode(v));
        return b.array();
    }
    // A bounded windowed-sinc low-pass for device fallback rates. No history
    // crosses a frame/mute boundary; direct-rate capture is untouched.
    private static double[] kernel(int ratio){
        double[] taps=new double[23];double cutoff=.45/ratio,total=0;
        for(int i=0;i<taps.length;i++){
            int x=i-11;double v=x==0?2*cutoff:Math.sin(2*Math.PI*cutoff*x)/(Math.PI*x);
            taps[i]=v*(.54-.46*Math.cos(2*Math.PI*i/22));total+=taps[i];
        }
        for(int i=0;i<taps.length;i++)taps[i]/=total;return taps;
    }
    private static final double[] FIR2=kernel(2),FIR3=kernel(3),FIR6=kernel(6);
    static void downsample(short[] raw,short[] out) {
        if(out.length==0||raw.length<out.length||raw.length%out.length!=0)throw new IllegalArgumentException();
        int step=raw.length/out.length;
        if(step==1){System.arraycopy(raw,0,out,0,out.length);return;}
        double[] taps=step==2?FIR2:step==3?FIR3:step==6?FIR6:null;
        if(taps==null)throw new IllegalArgumentException("rate");
        for(int i=0;i<out.length;i++){
            double sum=0;int center=i*step;
            for(int j=0;j<taps.length;j++)sum+=raw[Math.max(0,Math.min(raw.length-1,center+j-11))]*taps[j];
            out[i]=(short)Math.max(-32768,Math.min(32767,Math.round(sum)));
        }
    }
    static final class Mixer {
        private static final class Frame {
            final byte[] audio; final long at;
            Frame(byte[] a,long t) {audio=a; at=t;}
        }
        private static final class Source {
            final long stream; long seq=-1; boolean mic;
            final ArrayDeque<Frame> q=new ArrayDeque<>(3);
            Source(Peer p) {stream=p.stream; mic=p.mic;}
        }
        private final long self;
        private final int samples;
        private final VoiceSettings levels;
        private final Map<Long,Source> sources=new HashMap<>();
        Mixer(long self){this(self,new VoiceSettings());}
        Mixer(long self,VoiceSettings levels){this(self,levels,1);}
        Mixer(long self,VoiceSettings levels,int version){this.self=self;this.levels=levels;this.samples=samples(version);sum=new int[samples];}
        void localLevel(long id,int gain,boolean mute){
            levels.put(id,gain,mute);
            Source source=sources.get(id);
            if(source!=null && levels.level(id).effective()==0)source.q.clear();
        }
        void update(List<Peer> members) {
            Map<Long,Source> next=new HashMap<>();
            for(Peer p:members) if(p.id!=self) {
                Source s=sources.get(p.id);
                if(s==null || s.stream!=p.stream) s=new Source(p);
                if(!p.mic) s.q.clear();
                s.mic=p.mic; next.put(p.id,s);
            }
            sources.clear(); sources.putAll(next);
        }
        void offer(byte[] frame,long now) {
            if(frame.length!=17+samples || frame[0]!=2) throw new IllegalArgumentException();
            ByteBuffer b=ByteBuffer.wrap(frame); b.get();
            long id=b.getLong(), sid=Integer.toUnsignedLong(b.getInt()), seq=Integer.toUnsignedLong(b.getInt());
            if(id<=0 || id>MAX_ID || sid==0) throw new IllegalArgumentException();
            Source s=sources.get(id);
            if(s==null || !s.mic || sid!=s.stream || seq<=s.seq) return;
            s.seq=seq;
            if(levels.level(id).effective()==0)return;
            byte[] audio=new byte[samples]; b.get(audio);
            if(s.q.size()==3) s.q.removeFirst();
            s.q.addLast(new Frame(audio,now));
        }
        private final int[] sum;
        boolean mix(short[] out,long now) {
            if(out.length!=samples)throw new IllegalArgumentException();
            java.util.Arrays.fill(sum,0);
            int contributors=0;
            for(Map.Entry<Long,Source> entry:sources.entrySet()) {
                Source s=entry.getValue();int gain=levels.level(entry.getKey()).effective();
                if(gain==0){s.q.clear();continue;}
                while(!s.q.isEmpty() && now-s.q.peekFirst().at>160)s.q.removeFirst();
                Frame f=s.q.pollFirst();if(f==null)continue;
                contributors++;
                for(int i=0;i<samples;i++)sum[i]+=decode(f.audio[i])*gain/100;
            }
            if(contributors==0)return false;
            // Peak limit the entire 40ms mixed frame before the 16-bit conversion.
            // At most 7 sources × 200% × 32124 fits safely in an int.
            int peak=32767;for(int sample:sum)peak=Math.max(peak,Math.abs(sample));
            for(int i=0;i<samples;i++)out[i]=(short)Math.max(-32768,Math.min(32767,(long)sum[i]*32767/peak));
            return true;
        }
        void clear(){sources.clear();}
    }
    private VoiceWire(){}
}
