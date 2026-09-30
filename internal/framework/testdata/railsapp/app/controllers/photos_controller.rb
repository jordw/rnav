class PhotosController < ApplicationController
  def index
    @photos = Photo.recent
  end

  def show
    @photo = Photo.find(params[:id])
  end

  def like
    render "shared/watch_photo"
  end
end
