package app.takt.mobile;

import android.content.ContentResolver;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.ImageDecoder;
import android.graphics.Paint;
import android.graphics.Rect;
import android.net.Uri;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.util.Arrays;

/** A user-selected content URI only; sample on decode, square crop, clean baseline JPEG. */
final class AvatarPicker {
    static byte[] prepare(ContentResolver resolver,Uri uri)throws IOException {
        if(uri==null||!"content".equals(uri.getScheme()))throw new IOException("avatar selection");
        byte[] original;
        try(InputStream in=resolver.openInputStream(uri)){original=AvatarImage.read(in,AvatarImage.MAX_SOURCE);}
        Bitmap decoded=null,square=null;
        try{
            decoded=ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(original)),(decoder,info,source)->{
                int[] target=AvatarImage.target(info.getSize().getWidth(),info.getSize().getHeight());
                decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
                decoder.setTargetSize(target[0],target[1]);
                decoder.setOnPartialImageListener(error->false);
            });
            int w=decoded.getWidth(),h=decoded.getHeight();
            if(w<1||h<1||w>768||h>768)throw new IOException("avatar dimensions");
            int side=Math.min(w,h),left=(w-side)/2,top=(h-side)/2;
            square=Bitmap.createBitmap(AvatarImage.SIDE,AvatarImage.SIDE,Bitmap.Config.ARGB_8888);
            Canvas c=new Canvas(square);
            c.drawColor(0xff222433);
            c.drawBitmap(decoded,new Rect(left,top,left+side,top+side),new Rect(0,0,AvatarImage.SIDE,AvatarImage.SIDE),
                    new Paint(Paint.ANTI_ALIAS_FLAG|Paint.FILTER_BITMAP_FLAG));
            for(int quality:new int[]{88,76,64,52,40,28}){
                ByteArrayOutputStream output=new ByteArrayOutputStream();
                if(!square.compress(Bitmap.CompressFormat.JPEG,quality,output))throw new IOException("avatar encode");
                byte[] jpg=VisualImage.withoutMetadata(output.toByteArray());
                if(jpg.length<=AvatarImage.MAX_JPEG)return AvatarImage.checked(jpg);
            }
            throw new IOException("avatar too large");
        }finally{
            Arrays.fill(original,(byte)0);
            if(decoded!=null)decoded.recycle();
            if(square!=null)square.recycle();
        }
    }
    static Bitmap bitmap(byte[] bytes){
        AvatarImage.checked(bytes);
        Bitmap b=BitmapFactory.decodeByteArray(bytes,0,bytes.length);
        if(b==null)return null;
        if(b.getWidth()>AvatarImage.SIDE||b.getHeight()>AvatarImage.SIDE){b.recycle();return null;}
        return b;
    }
    private AvatarPicker(){}
}
