package app.takt.mobile;

import android.Manifest;
import android.annotation.SuppressLint;
import android.content.Context;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.ImageFormat;
import android.graphics.Matrix;
import android.hardware.camera2.*;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Size;
import android.util.Range;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.Collections;

/** Explicit foreground camera. Continuous bounded YUV frames, no audio, files or background service. */
final class CameraVisual implements VisualCapture {
    static final class Choice {
        final String id,label;
        Choice(String id,String label){this.id=id;this.label=label;}
    }
    static List<Choice> choices(Context c){
        List<Choice> result=new ArrayList<>();CameraManager manager=c.getSystemService(CameraManager.class);
        try{
            for(String id:manager.getCameraIdList()){
                Integer facing=manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
                String label=facing!=null&&facing==CameraCharacteristics.LENS_FACING_FRONT?"Фронтальная камера":
                    facing!=null&&facing==CameraCharacteristics.LENS_FACING_BACK?"Задняя камера":"Камера";
                result.add(new Choice(id,label+" · "+id));
            }
        }catch(Exception unavailable){}
        return result;
    }
    private final Context context;private final String cameraId;private final int width,height,fps,rotation;
    private final Sink sink;
    private HandlerThread thread;private Handler worker;private ImageReader reader;
    private CameraDevice device;private CameraCaptureSession session;
    private CaptureRequest request;
    private final VisualEncode.Adaptive encoder;
    private int[] argb;
    private volatile boolean closed;
    private long lastFrame,lastImage;
    CameraVisual(Context context,String cameraId,int w,int h,int fps,int displayRotation,Sink sink){
        this(context,cameraId,w,h,fps,displayRotation,VisualProfile.LEGACY,sink);
    }
    CameraVisual(Context context,String cameraId,int w,int h,int fps,int displayRotation,VisualProfile profile,Sink sink){
        this.context=context.getApplicationContext();this.cameraId=cameraId;width=w;height=h;this.fps=fps;rotation=displayRotation;this.sink=sink;
        encoder=new VisualEncode.Adaptive(profile,fps,false);
    }
    void start(){
        if(context.checkSelfPermission(Manifest.permission.CAMERA)!=PackageManager.PERMISSION_GRANTED){sink.ended("Нет разрешения на камеру.");return;}
        thread=new HandlerThread("takt-camera");thread.start();worker=new Handler(thread.getLooper());worker.post(this::open);
    }
    @SuppressLint("MissingPermission")
    private void open(){
        if(closed)return;
        try{
            CameraManager manager=context.getSystemService(CameraManager.class);
            CameraCharacteristics cc=manager.getCameraCharacteristics(cameraId);
            StreamConfigurationMap map=cc.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            if(map==null)throw new IllegalStateException();
            Size[] sizes=map.getOutputSizes(ImageFormat.YUV_420_888);
            Size chosen=null;long distance=Long.MAX_VALUE;
            if(sizes!=null)for(Size v:sizes){
                long area=(long)v.getWidth()*v.getHeight();
                if(area>1280L*960||v.getWidth()<32||v.getHeight()<32)continue;
                long duration=map.getOutputMinFrameDuration(ImageFormat.YUV_420_888,v);
                long d=Math.abs(area-(long)width*height)+(duration>1000000000L/fps?1200000:0);
                if(d<distance){chosen=v;distance=d;}
            }
            if(chosen==null)throw new IllegalStateException();
            reader=ImageReader.newInstance(chosen.getWidth(),chosen.getHeight(),ImageFormat.YUV_420_888,2);
            argb=new int[chosen.getWidth()*chosen.getHeight()];
            Integer angle=cc.get(CameraCharacteristics.SENSOR_ORIENTATION),facing=cc.get(CameraCharacteristics.LENS_FACING);
            int sensor=angle==null?0:angle;boolean front=facing!=null&&facing==CameraCharacteristics.LENS_FACING_FRONT;
            int rotate=(sensor+(front?rotation:-rotation)+360)%360;
            reader.setOnImageAvailableListener(r->read(r,rotate),worker);
            manager.openCamera(cameraId,context.getMainExecutor(),new CameraDevice.StateCallback(){
                @Override public void onOpened(CameraDevice d){
                    if(closed){d.close();return;}
                    if(!worker.post(()->{
                    if(closed){d.close();return;}device=d;
                    try{
                        device.createCaptureSession(Collections.singletonList(reader.getSurface()),new CameraCaptureSession.StateCallback(){
                            @Override public void onConfigured(CameraCaptureSession s){
                                if(closed){s.close();return;}session=s;
                                try{
                                    CaptureRequest.Builder b=d.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
                                    b.addTarget(reader.getSurface());
                                    Range<Integer>[] ranges=cc.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES);
                                    Range<Integer> best=null;int score=Integer.MAX_VALUE;
                                    if(ranges!=null)for(Range<Integer> r:ranges){
                                        if(r.getUpper()<fps)continue;
                                        int n=Math.abs(r.getUpper()-fps)*2+Math.abs(r.getLower()-fps);
                                        if(n<score){score=n;best=r;}
                                    }
                                    if(best!=null)b.set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE,best);
                                    b.set(CaptureRequest.CONTROL_AE_MODE,CaptureRequest.CONTROL_AE_MODE_ON);
                                    b.set(CaptureRequest.FLASH_MODE,CaptureRequest.FLASH_MODE_OFF);
                                    request=b.build();session.setRepeatingRequest(request,null,worker);
                                    lastImage=android.os.SystemClock.elapsedRealtime();worker.postDelayed(watchdog,2000);
                                }catch(Exception e){fail();}
                            }
                            @Override public void onConfigureFailed(CameraCaptureSession s){s.close();fail();}
                        },worker);
                    }catch(Exception e){fail();}
                    }))d.close();
                }
                @Override public void onDisconnected(CameraDevice d){d.close();fail();}
                @Override public void onError(CameraDevice d,int error){d.close();fail();}
            });
        }catch(Exception e){fail();}
    }
    private final Runnable watchdog=new Runnable(){
        @Override public void run(){
            if(closed)return;
            if(android.os.SystemClock.elapsedRealtime()-lastImage>5000){fail();return;}
            worker.postDelayed(this,2000);
        }
    };
    private static int limit(int n){return Math.max(0,Math.min(255,n));}
    // Respect the camera-reported crop, row and pixel strides, including
    // interleaved chroma and a truncated last row. Check before allocation.
    private static final class PlaneBytes {
        final ByteBuffer b;final int base,row,pixel;
        PlaneBytes(Image.Plane plane,int lastX,int lastY){
            b=plane.getBuffer();base=b.position();row=plane.getRowStride();pixel=plane.getPixelStride();
            if(row<=0||pixel<=0||lastX<0||lastY<0||(long)lastX*pixel>=row||
                    (long)base+(long)lastY*row+(long)lastX*pixel>=b.limit())throw new IllegalArgumentException("plane");
        }
        int at(int x,int y){return b.get(base+y*row+x*pixel)&255;}
    }
    private void read(ImageReader source,int angle){
        try(Image image=source.acquireLatestImage()){
            if(image==null||closed)return;
            long n=android.os.SystemClock.elapsedRealtime();lastImage=n;
            if(n-lastFrame<(1000+fps-1)/fps)return;
            lastFrame=n; // Bound processing even when congestion drops the frame.
            int fullW=image.getWidth(),fullH=image.getHeight();
            android.graphics.Rect crop=image.getCropRect();
            if(crop.left<0||crop.top<0||crop.right>fullW||crop.bottom>fullH)return;
            int w=crop.width(),h=crop.height();
            if(w<=0||h<=0||(long)w*h>1280L*960||argb==null||argb.length<(long)w*h)return;
            Image.Plane[] planes=image.getPlanes();if(planes.length!=3)return;
            PlaneBytes yb=new PlaneBytes(planes[0],crop.right-1,crop.bottom-1);
            PlaneBytes ub=new PlaneBytes(planes[1],(crop.right-1)/2,(crop.bottom-1)/2);
            PlaneBytes vb=new PlaneBytes(planes[2],(crop.right-1)/2,(crop.bottom-1)/2);
            // Integer limited-range YUV→RGB. Reuse the only full-size scratch.
            for(int row=0;row<h;row++)for(int col=0;col<w;col++){
                int x=crop.left+col,yPos=crop.top+row;
                int y=Math.max(0,yb.at(x,yPos)-16)*298;
                int u=ub.at(x/2,yPos/2)-128,v=vb.at(x/2,yPos/2)-128;
                argb[row*w+col]=0xff000000|limit((y+409*v+128)>>8)<<16|limit((y-100*u-208*v+128)>>8)<<8|limit((y+516*u+128)>>8);
            }
            if(closed)return;
            Bitmap imageBitmap=Bitmap.createBitmap(argb,w,h,Bitmap.Config.ARGB_8888);
            Bitmap rotated=imageBitmap;
            try{
                if(angle!=0){Matrix m=new Matrix();m.postRotate(angle);rotated=Bitmap.createBitmap(imageBitmap,0,0,imageBitmap.getWidth(),imageBitmap.getHeight(),m,true);}
                byte[] jpeg=encoder.jpeg(rotated,width,height);
                boolean sent=jpeg!=null&&!closed&&sink.frame(jpeg);if(jpeg==null&&!closed)sink.dropped();encoder.feedback(jpeg,sent);
            }finally{if(rotated!=imageBitmap)rotated.recycle();imageBitmap.recycle();}
        }catch(RuntimeException e){fail();}
    }
    private void fail(){if(!closed){close();sink.ended("Камера недоступна.");}}
    @Override public void close(){
        if(closed)return;closed=true;
        Handler h=worker;if(h!=null)h.post(()->{
            h.removeCallbacksAndMessages(null);
            if(session!=null){try{session.close();}catch(RuntimeException ignored){}session=null;}
            if(device!=null){try{device.close();}catch(RuntimeException ignored){}device=null;}
            if(reader!=null){reader.close();reader=null;}
            if(argb!=null)java.util.Arrays.fill(argb,0);argb=null;
            thread.quitSafely();
        });
    }
}
