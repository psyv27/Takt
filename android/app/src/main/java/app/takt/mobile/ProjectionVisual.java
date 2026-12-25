package app.takt.mobile;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.PixelFormat;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.Image;
import android.media.ImageReader;
import android.media.projection.MediaProjection;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.os.PowerManager;

/** Fresh user-approved MediaProjection only. Service owns this resource. */
final class ProjectionVisual implements VisualCapture {
    private final Context context;private final MediaProjection projection;private final int w,h,dpi,fps;private final Sink sink;private final VisualEncode.Adaptive encoder;
    private final Handler main=new Handler(Looper.getMainLooper());
    private HandlerThread thread;private Handler worker;private ImageReader reader;private VirtualDisplay display;
    private volatile boolean closed;private long lastFrame;
    private int[] pixels;private byte[] rgba;private int failures;
    private final MediaProjection.Callback callback=new MediaProjection.Callback(){
        @Override public void onStop(){if(!closed){close();sink.ended("Android завершил демонстрацию.");}}
    };
    ProjectionVisual(Context context,MediaProjection projection,int w,int h,int dpi,int fps,Sink sink){
        this(context,projection,w,h,dpi,fps,VisualProfile.LEGACY,sink);
    }
    ProjectionVisual(Context context,MediaProjection projection,int w,int h,int dpi,int fps,VisualProfile profile,Sink sink){
        this.context=context;this.projection=projection;this.w=w;this.h=h;this.dpi=dpi;this.fps=fps;this.sink=sink;
        encoder=new VisualEncode.Adaptive(profile,fps,true);
    }
    void start(){
        if(closed)return;
        try{
            projection.registerCallback(callback,main);
            thread=new HandlerThread("takt-projection");thread.start();worker=new Handler(thread.getLooper());
            pixels=new int[w*h];rgba=new byte[w*4];
            reader=ImageReader.newInstance(w,h,PixelFormat.RGBA_8888,2);
            reader.setOnImageAvailableListener(this::read,worker);
            // One virtual display for one consent. No cached/reused result Intent.
            display=projection.createVirtualDisplay("Takt screen share",w,h,dpi,DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                reader.getSurface(),null,worker);
            if(display==null)throw new IllegalStateException();
        }catch(RuntimeException failure){close();sink.ended("Не удалось начать демонстрацию.");}
    }
    private void read(ImageReader source){
        try(Image frame=source.acquireLatestImage()){
            if(frame==null||closed)return;
            if(!context.getSystemService(PowerManager.class).isInteractive()){main.post(()->{close();sink.ended("Экран выключен.");});return;}
            long n=android.os.SystemClock.elapsedRealtime();if(n-lastFrame<(1000+fps-1)/fps)return;
            lastFrame=n;
            Image.Plane plane=frame.getPlanes()[0];int pixel=plane.getPixelStride(),stride=plane.getRowStride();
            if(pixel!=4||frame.getWidth()!=w||frame.getHeight()!=h||stride%pixel!=0||stride/pixel<w||stride/pixel>w+256)return;
            java.nio.ByteBuffer bytes=plane.getBuffer();int start=bytes.position();
            if((long)(h-1)*stride+w*4>bytes.remaining())throw new IllegalArgumentException();
            for(int y=0;y<h;y++){
                bytes.position(start+y*stride);bytes.get(rgba,0,w*4);
                for(int x=0;x<w;x++){
                    int k=x*4;pixels[y*w+x]=0xff000000|((rgba[k]&255)<<16)|((rgba[k+1]&255)<<8)|(rgba[k+2]&255);
                }
            }
            Bitmap bitmap=Bitmap.createBitmap(w,h,Bitmap.Config.ARGB_8888);
            try{
                bitmap.setPixels(pixels,0,w,0,0,w,h);
                byte[] jpg=encoder.jpeg(bitmap,w,h);
                if(!closed){failures=0;boolean sent=jpg!=null&&sink.frame(jpg);if(jpg==null)sink.dropped();encoder.feedback(jpg,sent);}
            }finally{bitmap.recycle();}
        }catch(RuntimeException unavailable){
            if(!closed&&++failures>=5)main.post(()->{close();sink.ended("Формат экрана недоступен.");});
        }
    }
    @Override public void close(){
        if(closed)return;closed=true;
        try{projection.unregisterCallback(callback);}catch(RuntimeException ignored){}
        if(display!=null){try{display.release();}catch(RuntimeException ignored){}display=null;}
        if(reader!=null){try{reader.close();}catch(RuntimeException ignored){}reader=null;}
        try{projection.stop();}catch(RuntimeException ignored){}
        if(thread!=null){thread.quitSafely();thread=null;}
    }
}
